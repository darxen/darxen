import 'dart:convert';
import 'dart:typed_data';

import 'package:clock/clock.dart';
import 'package:darxen/src/warning_feed.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:http/http.dart' as http;
import 'package:http/testing.dart';

/// A [WarningStore] without Rust: pages are `{"next": url, "id": n}`, and it
/// records what it was given.
class FakeWarningStore implements WarningStore {
  final nws = <String>[];
  final iem = <String>[];
  final pruned = <int>[];
  List<WarningShape> shapes = const [];
  WarningDetail? detail;

  /// Arguments of each `activeAt` call.
  final asked = <(int, double, double)>[];

  @override
  String historyUrl(int startEpoch, int endEpoch) =>
      'https://nws.test/alerts?start=$startEpoch&end=$endEpoch';

  @override
  String activeUrl() => 'https://nws.test/alerts/active';

  @override
  String iemUrl(int epoch) => 'https://iem.test/sbw?ts=$epoch';

  @override
  Future<String?> ingestNws(String json) async {
    nws.add(json);
    return (jsonDecode(json) as Map)['next'] as String?;
  }

  @override
  Future<void> ingestIem(String json) async => iem.add(json);

  @override
  void pruneBefore(int epoch) => pruned.add(epoch);

  @override
  List<WarningShape> activeAt(int epoch, double siteLat, double siteLon) {
    asked.add((epoch, siteLat, siteLon));
    return shapes;
  }

  @override
  WarningDetail? hitTest(
    int epoch,
    double siteLat,
    double siteLon,
    double xKm,
    double yKm,
  ) => detail;
}

const now = 1796000000;

void main() {
  late FakeWarningStore store;
  late List<Uri> requested;
  late List<Map<String, String>> headers;

  /// Answers NWS with [nws] (status, body) per request, IEM with 200.
  MockClient server(Iterable<(int, String)> Function(Uri url) nws) =>
      MockClient((request) async {
        requested.add(request.url);
        headers.add(request.headers);
        if (request.url.host == 'iem.test')
          return http.Response('{"iem": true}', 200);
        final (status, body) = nws(request.url).first;
        return http.Response(body, status);
      });

  setUp(() {
    store = FakeWarningStore();
    requested = [];
    headers = [];
  });

  test('history follows pagination until there is no next page', () async {
    final feed = WarningFeed(
      store: store,
      client: server((url) {
        final page = url.queryParameters['page'];
        return [
          switch (page) {
            null => (
              200,
              '{"id": 1, "next": "https://nws.test/alerts?page=2"}',
            ),
            '2' => (200, '{"id": 2, "next": "https://nws.test/alerts?page=3"}'),
            _ => (200, '{"id": 3}'),
          },
        ];
      }),
    );
    await withClock(
      Clock.fixed(DateTime.fromMillisecondsSinceEpoch(now * 1000)),
      () async {
        await feed.cover(oldestEpoch: now - 3600, newestEpoch: now - 60);
      },
    );
    expect(requested.map((u) => u.toString()), [
      // Two hours before the oldest frame, so warnings issued earlier and
      // still in effect are included.
      'https://nws.test/alerts?start=${now - 3600 - 7200}&end=$now',
      'https://nws.test/alerts?page=2',
      'https://nws.test/alerts?page=3',
    ]);
    expect(store.nws.map((j) => jsonDecode(j)['id']), [1, 2, 3]);
    expect(store.pruned, [
      now - 3600,
    ], reason: 'events that ended before the oldest frame');
    expect(feed.revision.value, 1);
    expect(headers.first['User-Agent'], warningUserAgent);
    expect(headers.first['Accept'], 'application/geo+json');

    // The same window again: nothing new to fetch.
    await feed.cover(oldestEpoch: now - 3000, newestEpoch: now);
    expect(requested, hasLength(3));
    // Further back: the history again, from there.
    await withClock(
      Clock.fixed(DateTime.fromMillisecondsSinceEpoch(now * 1000)),
      () async {
        await feed.cover(oldestEpoch: now - 5400, newestEpoch: now);
      },
    );
    expect(requested[3].queryParameters['start'], '${now - 5400 - 7200}');
    feed.dispose();
  });

  test(
    'falls back to IEM after two NWS failures, then tries NWS again',
    () async {
      var up = false;
      final feed = WarningFeed(
        store: store,
        client: server((_) => [up ? (200, '{}') : (503, 'down')]),
      );
      await feed.cover(
        oldestEpoch: now - 3600,
        newestEpoch: now - 120,
      ); // history: failure 1
      expect(feed.failures, 1);
      expect(store.iem, isEmpty);
      await feed.poll(); // failure 2: IEM for the newest frame
      expect(feed.failures, 2);
      expect(requested.last.toString(), 'https://iem.test/sbw?ts=${now - 120}');
      expect(store.iem, ['{"iem": true}']);
      expect(feed.source, 'IEM');
      expect(feed.revision.value, 1);
      up = true;
      await feed.poll(); // NWS again, and it answers
      expect(requested.last.toString(), 'https://nws.test/alerts/active');
      expect((feed.failures, feed.source), (0, 'NWS'));
      expect(store.nws, ['{}']);
      expect(store.pruned.last, now - 3600);
      up = false;
      await feed.poll(); // one failure alone stays on NWS
      expect((feed.failures, store.iem.length), (1, 1));
      feed.dispose();
    },
  );

  testWidgets('polls every minute only in the foreground', (tester) async {
    // Fake time: the feed's timer runs on the test's clock.
    final feed = WarningFeed(
      store: store,
      client: server((_) => [(200, '{}')]),
    );
    expect(feed.polling, isFalse, reason: 'nothing to cover yet');
    feed.cover(oldestEpoch: now - 600, newestEpoch: now);
    await tester.pump();
    expect(feed.polling, isTrue);
    final history = requested.length;
    expect(history, 1);

    await tester.pump(const Duration(seconds: 61));
    expect(requested.length, history + 1);
    expect(requested.last.path, '/alerts/active');

    feed.setForeground(false);
    expect(feed.polling, isFalse);
    await tester.pump(const Duration(minutes: 5));
    expect(requested.length, history + 1, reason: 'no polls in the background');

    feed.setForeground(true); // polls at once on return
    await tester.pump();
    expect(feed.polling, isTrue);
    expect(requested.length, history + 2);
    await tester.pump(const Duration(seconds: 61));
    expect(requested.length, history + 3);
    feed.dispose();
    expect(feed.polling, isFalse);
  });

  test('the summary counts each event once, most severe first', () {
    WarningShape shape(
      String key,
      String short,
      int severity, {
      String source = 'NWS',
    }) => WarningShape(
      key: key,
      phenomenon: '',
      event: '',
      shortName: short,
      severity: severity,
      color: 0xFFFF2020,
      widthPx: 2.5,
      fillAlpha: 0,
      ringKm: Float32List(0),
      expiresEpoch: 0,
      source: source,
    );
    expect(warningSummary(const []), isNull);
    expect(
      warningSummary([
        shape('a', 'severe', 4),
        shape('b', 'tornado', 6),
        shape('b', 'tornado', 6), // a second ring of the same event
        shape('c', 'severe', 4),
        shape('d', 'tornado', 6),
        shape('e', 'flash flood', 2),
      ]),
      '2 tornado · 2 severe · 1 flash flood',
    );
    expect(
      warningSummary([shape('a', 'severe', 4, source: 'IEM')]),
      '1 severe (IEM)',
    );
  });
}
