import 'dart:convert';

import 'package:clock/clock.dart' as pkg;
import 'package:darxen/src/clock.dart';
import 'package:darxen/src/replay.dart';
import 'package:darxen/src/rust/api/replay.dart' show ReplayInfo;
import 'package:darxen/src/warning_feed.dart';
import 'package:darxen/widgets/radar_info_overlay.dart';
import 'package:darxen/widgets/site_layer.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart' show PlatformInt64Util;
import 'package:flutter_test/flutter_test.dart';
import 'package:http/http.dart' as http;
import 'package:http/testing.dart';

import 'radar_info_overlay_test.dart' show FakeAnnotator, baseConfig, est, mockFrame;
import 'site_layer_test.dart' show FakeSiteLookup, site;
import 'warning_feed_test.dart' show FakeWarningStore;

/// 2024-10-09T21:10Z: the Fort Pierce tornado.
const focus = 1728508200;

ReplayInfo milton() => ReplayInfo(
  slug: 'milton-2024',
  title: 'Hurricane Milton: Fort Pierce tornado and landfall',
  sites: const ['KMLB', 'KTBW'],
  focusEpoch: PlatformInt64Util.from(focus),
);

void main() {
  group('the app clock', () {
    tearDown(() => setAppClock(const pkg.Clock()));

    test('is the system clock until a replay sets one', () {
      expect(clock.now().difference(DateTime.now()).inSeconds.abs(), lessThan(5));
      setAppClock(pkg.Clock.fixed(DateTime.utc(2024, 10, 9, 21, 10)));
      expect(clock.now(), DateTime.utc(2024, 10, 9, 21, 10));
    });

    test('a zone\'s clock (a test\'s) wins over the replay\'s', () {
      setAppClock(pkg.Clock.fixed(DateTime.utc(2024, 10, 9, 21, 10)));
      withClock(pkg.Clock.fixed(DateTime.utc(2000)), () => expect(clock.now(), DateTime.utc(2000)));
    });

    test('a simulated clock runs at its speed from its anchor', () {
      final real = DateTime.now().millisecondsSinceEpoch;
      final stopped = simulatedClock(anchorMs: focus * 1000, realAnchorMs: real - 60000, speed: 0);
      expect(stopped.now().millisecondsSinceEpoch ~/ 1000, focus);
      final fast = simulatedClock(anchorMs: focus * 1000, realAnchorMs: real - 60000, speed: 10);
      expect(fast.now().millisecondsSinceEpoch ~/ 1000 - focus, closeTo(600, 2), reason: 'a minute is ten');
    });
  });

  test('no replay without the defines; none on the web either', () {
    configureReplay(archive: '', clockSpec: '');
    expect((replayEvent, archiveTag), (null, null));
  });

  test('the national map keeps the event\'s radars', () {
    final all = FakeSiteLookup([site('KTBW'), site('KTLX'), site('KMLB')], [(0, 0), (120, 80), (200, -10)]);
    final subset = SubsetSiteLookup(all, ['kmlb', 'KTBW']);
    expect(subset.sites.map((s) => s.icao), ['KTBW', 'KMLB'], reason: 'in the table\'s order');
    expect(subset.project(27, -82), [0, 0, 200, -10]);
    expect(subset.unproject(27, -82, 10, 0).lonDeg, closeTo(-82 + 10 / 111, 1e-9));
    final far = SubsetSiteLookup(all, ['KTLX']);
    expect(far.nearest(0, 0, 50), 0, reason: 'its own index');
    expect(far.nearest(10, 10, 50), isNull);
    expect(greatCircleKm(27, -82, 28, -82), closeTo(111.2, 0.2));
  });

  test('a replay\'s warnings come from IEM, sampled across the loop', () async {
    final store = FakeWarningStore();
    final asked = <Uri>[];
    final feed = WarningFeed(
      store: store,
      iemOnly: true,
      client: MockClient((request) async {
        asked.add(request.url);
        return http.Response(jsonEncode({'features': []}), 200);
      }),
    );
    addTearDown(feed.dispose);
    // A loop from 20:40 to 21:08: samples at 20:40, 20:50, 21:00 and 21:08.
    await withClock(pkg.Clock.fixed(DateTime.fromMillisecondsSinceEpoch(focus * 1000)), () async {
      await feed.cover(oldestEpoch: focus - 1800, newestEpoch: focus - 120);
    });
    expect(asked.map((u) => u.queryParameters['ts']), [
      for (final t in [focus - 1800, focus - 1200, focus - 600, focus - 120]) '$t',
    ]);
    expect(asked.every((u) => u.host == 'iem.test'), isTrue, reason: 'never the NWS API');
    expect((feed.source, feed.revision.value, store.iem.length), ('IEM', 1, 4));
    // The same loop again: nothing new; a poll asks for now.
    await feed.cover(oldestEpoch: focus - 1800, newestEpoch: focus - 120);
    expect(asked, hasLength(4));
    await withClock(pkg.Clock.fixed(DateTime.fromMillisecondsSinceEpoch(focus * 1000)), feed.poll);
    expect(asked.last.queryParameters['ts'], '$focus');
  });

  testWidgets('the info box says a replay is a replay', (tester) async {
    replayEventForTest = milton();
    addTearDown(() => replayEventForTest = null);
    expect(archiveTag, 'Archive · Hurricane Milton: Fort Pierce tornado and landfall');
    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: SizedBox(
          width: 800,
          height: 600,
          child: RadarInfoOverlay(
            frame: mockFrame(scanEpoch: focus),
            config: baseConfig,
            siteIcao: 'KMLB',
            annotate: FakeAnnotator().call,
            localZone: est,
          ),
        ),
      ),
    );
    expect(find.textContaining('Archive · Hurricane Milton'), findsOneWidget);
  });
}
