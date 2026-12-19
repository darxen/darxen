import 'dart:io';

import 'package:darxen/src/browser_frame_store.dart';
import 'package:darxen/src/clock.dart';
import 'package:darxen/src/rust/api/annotation.dart';
import 'package:darxen/src/rust/api/live.dart';
import 'package:darxen/src/rust/api/radar.dart';
import 'package:darxen/src/rust/frb_generated.dart';
import 'package:darxen/src/web_live_watch.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:http/http.dart' as http;
import 'package:http/testing.dart';
import 'package:integration_test/integration_test.dart';

/// The web watcher with the real Rust side (`api::web_live`), against a fake
/// server holding the two KRTX SAILS fixtures: base cut in slot 7, its SAILS
/// repeat in slot 8.
void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  setUpAll(() async => RustLib.init());

  const dir = '/SL.us008001/DF.of/DC.radar/DS.p94r0/SI.krtx/';
  final samples = '../crates/darxen_core/tests/samples';
  final files = {
    7: File('$samples/sails-krtx-base.sn').readAsBytesSync(),
    8: File('$samples/sails-krtx-supp.sn').readAsBytesSync(),
  };
  // Apache's index page, as tgftp serves it.
  final index =
      '''
<html><head><title>Index of $dir</title></head><body><table>
<tr><td><a href="sn.0007">sn.0007</a></td><td align="right">24-Nov-2026 23:20  </td><td align="right"> 95K</td></tr>
<tr><td><a href="sn.0008">sn.0008</a></td><td align="right">24-Nov-2026 23:24  </td><td align="right"> 96K</td></tr>
</table></body></html>
''';
  final requests = <String>[];
  final client = MockClient((request) async {
    requests.add('${request.url.path}?${request.url.query}');
    final path = request.url.path.replaceFirst('/tgftp', '');
    if (path == dir) return http.Response(index, 200);
    final seq = int.parse(path.substring(path.length - 4));
    return http.Response.bytes(files[seq]!, 200);
  });

  testWidgets(
    'a cold watch downloads, classifies and decodes through Rust memory',
    (tester) async {
      final store = MemoryFrameStore();
      final watch = WebLiveWatch(
        'live://KRTX/N0Q',
        frameCount: 12,
        client: client,
        store: store,
        baseUrl: '/tgftp',
      );
      final updates = <LiveUpdate>[];
      final subscription = watch.subscribe().listen(updates.add);
      for (
        var i = 0;
        i < 200 && (updates.isEmpty || updates.last.frames.length < 2);
        i++
      ) {
        await tester.runAsync(
          () => Future<void>.delayed(const Duration(milliseconds: 10)),
        );
      }
      final last = updates.last;
      expect(last.site, 'KRTX');
      expect(last.product, 'N0Q');
      expect(
        [for (final f in last.frames) (f.seq, f.cut, f.sailsIndex)],
        [(7, FrameCut.base, 0), (8, FrameCut.supplemental, 1)],
      );
      // `?m=` is the listed mtime: 2026-11-24 23:24Z for slot 8.
      expect(requests, contains('/tgftp${dir}sn.0008?m=1795562640'));
      expect(last.frames.first.path, startsWith('webcache://krtx/DS.p94r0/'));

      final frame = await tester.runAsync(
        () => parseRadarFile(path: last.frames.last.path),
      );
      expect(frame!.info.elevationNumber, 7);
      expect(frame.siteId, 'RTX');

      // A reload: the stored frames come back at once, classified again.
      await subscription.cancel();
      final reloaded = WebLiveWatch(
        'live://KRTX/N0Q',
        frameCount: 12,
        client: MockClient((_) async => throw http.ClientException('offline')),
        store: store,
        baseUrl: '/tgftp',
      );
      final again = <LiveUpdate>[];
      final second = reloaded.subscribe().listen(again.add);
      for (var i = 0; i < 200 && again.length < 2; i++) {
        await tester.runAsync(
          () => Future<void>.delayed(const Duration(milliseconds: 10)),
        );
      }
      expect(again.first.frames.map((f) => f.cut), [
        FrameCut.base,
        FrameCut.supplemental,
      ]);
      expect(again.last.offline, isTrue);
      await second.cancel();
      final freed = await tester.runAsync(
        () =>
            parseRadarFile(path: last.frames.last.path)
                .then((_) => 'decoded', onError: (Object e) => '$e'),
      );
      expect(
        freed,
        contains('not in the web cache'),
        reason: 'stopping freed the bytes',
      );
    },
  );

  testWidgets('an HD watch lists and downloads from the AWS bucket', (
    tester,
  ) async {
    final aws = '../crates/darxen_fetch/tests/data/aws';
    final hour = File('$aws/tbw_n0b_hour.xml').readAsStringSync();
    final n0b = File('$aws/TBW_N0B_2026_12_19_02_58_56').readAsBytesSync();
    const empty =
        '<ListBucketResult xmlns="http://s3.amazonaws.com/doc/2006-03-01/">'
        '<IsTruncated>false</IsTruncated></ListBucketResult>';
    final bucket = <Uri>[];
    final client = MockClient((request) async {
      bucket.add(request.url);
      if (request.url.host != 'bucket.test') return http.Response('', 404);
      final prefix = request.url.queryParameters['prefix'];
      if (prefix == 'TBW_N0B_2026_12_19_02') return http.Response(hour, 200);
      if (prefix != null) return http.Response(empty, 200);
      if (request.url.path == '/TBW_N0B_2026_12_19_02_58_56')
        return http.Response.bytes(n0b, 200);
      return http.Response('', 404);
    });
    // Just after the fixture's hour.
    setAppClock(Clock.fixed(DateTime.utc(2026, 12, 19, 3, 1)));
    addTearDown(() => setAppClock(const Clock()));
    final watch = WebLiveWatch(
      'live://KTBW/N0B',
      frameCount: 1,
      client: client,
      store: MemoryFrameStore(),
      baseUrl: '/tgftp',
      awsBaseUrl: 'https://bucket.test',
    );
    final updates = <LiveUpdate>[];
    final subscription = watch.subscribe().listen(updates.add);
    for (
      var i = 0;
      i < 200 && (updates.isEmpty || updates.last.frames.isEmpty);
      i++
    ) {
      await tester.runAsync(
        () => Future<void>.delayed(const Duration(milliseconds: 10)),
      );
    }
    final last = updates.last;
    expect(last.product, 'N0B');
    expect(last.transport, 'AWS');
    expect(last.frames.single.path, startsWith('webcache://ktbw/DS.00n0b/'));
    expect(
      bucket.every((u) => u.host == 'bucket.test'),
      isTrue,
      reason: 'no tgftp',
    );
    expect(
      [for (final u in bucket) u.queryParameters['prefix'] ?? u.path],
      [
        'TBW_N0B_2026_12_19_01',
        'TBW_N0B_2026_12_19_02',
        'TBW_N0B_2026_12_19_03',
        '/TBW_N0B_2026_12_19_02_58_56',
      ],
    );
    final frame = await tester.runAsync(
      () => parseRadarFile(path: last.frames.single.path),
    );
    expect(frame!.siteId, 'TBW');
    expect(frame.info.productCode, 153);
    await subscription.cancel();
  });
}
