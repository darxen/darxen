import 'dart:io';
import 'dart:ui' as ui;

import 'package:darxen/main.dart';
import 'package:darxen/src/app_prefs.dart';
import 'package:darxen/src/clock.dart';
import 'package:darxen/src/replay.dart';
import 'package:darxen/src/rust/api/annotation.dart';
import 'package:darxen/src/rust/frb_generated.dart';
import 'package:darxen/src/warning_feed.dart';
import 'package:darxen/widgets/site_layer.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:http/http.dart' as http;
import 'package:http/testing.dart';
import 'package:integration_test/integration_test.dart';
import 'package:material_ui/material_ui.dart';

/// Hurricane Milton, fetched by `darxen-archive fetch milton-2024` into the
/// archive beside the repository (or `--dart-define=DARXEN_ARCHIVE=…`).
final _event = Directory(
  archiveDefine.isNotEmpty ? archiveDefine : '../../archive/milton-2024',
).absolute.path;

/// The Fort Pierce tornado, at 30× so new scans arrive within the test.
const _clock = '2024-10-09T21:10Z@30x';
final _focus = DateTime.utc(2024, 10, 9, 21, 10);

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  final fetched = File('$_event/event.json').existsSync();

  testWidgets(
    'Milton replays as live: KMLB at the tornado, KTBW, and not KTLX',
    (tester) async {
      tester.view.physicalSize = const Size(1280, 800);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await RustLib.init();
      configureReplay(archive: _event, clockSpec: _clock);
      expect(replayEvent?.sites, ['KMLB', 'KTBW']);
      final started = DateTime.now();
      expect(
        clock.now().difference(_focus).inMinutes,
        lessThan(2),
        reason: 'the simulated now',
      );

      // The radar comes from the archive; IEM, which has the warnings,
      // answers with none, so the test needs no network.
      final iem = <Uri>[];
      final warnings = WarningLayer(
        WarningFeed(
          store: RustWarningStore(),
          iemOnly: true,
          client: MockClient((request) async {
            iem.add(request.url);
            return http.Response(
              '{"type":"FeatureCollection","features":[]}',
              200,
            );
          }),
        ),
      );
      final shot = GlobalKey();
      await tester.pumpWidget(
        RepaintBoundary(
          key: shot,
          child: DarxenApp(
            config: ValueNotifier(defaultAnnotationConfig()),
            warnings: warnings,
            prefs: AppPrefs(MemoryStore({'v1.site': replayEvent!.sites.first})),
            siteLookup: SubsetSiteLookup(
              const FfiSiteLookup(),
              replayEvent!.sites,
            ),
          ),
        ),
      );
      final home = tester.state<RadarHomeState>(find.byType(RadarHome));

      Future<void> waitFor(
        bool Function() done,
        String what, {
        int seconds = 60,
      }) async {
        for (var i = 0; i < seconds * 10 && !done(); i++) {
          await tester.runAsync(
            () => Future<void>.delayed(const Duration(milliseconds: 100)),
          );
          await tester.pump();
        }
        expect(done(), isTrue, reason: what);
      }

      int? newestScan() =>
          home.sources?.active?.frames.lastOrNull?.scanTimeEpoch.toInt();
      await waitFor(
        () =>
            home.sources?.activeSite == 'KMLB' &&
            (home.sources?.active?.frames.length ?? 0) >= 6,
        'KMLB loop',
      );
      // The info box comes with the first decoded frame, which takes real
      // time: a cached archive lists the loop before that.
      await waitFor(
        () => find.textContaining('VCP').evaluate().isNotEmpty,
        'the info box',
      );
      final scan = DateTime.fromMillisecondsSinceEpoch(
        newestScan()! * 1000,
        isUtc: true,
      );
      expect(
        scan.isAfter(_focus.subtract(const Duration(minutes: 10))),
        isTrue,
        reason: 'scans up to the focus: $scan',
      );
      expect(
        scan.isBefore(clock.now()),
        isTrue,
        reason: 'none after the simulated now',
      );
      expect(find.textContaining('No recent scans'), findsNothing);
      await _save(tester, shot, 'build/archive_replay_kmlb.png');

      // At 30×, the next volume scan (about 5 min) arrives within half a minute.
      final first = newestScan()!;
      await waitFor(
        () => (newestScan() ?? 0) > first,
        'a new scan as the clock passes it',
        seconds: 45,
      );
      final elapsed = DateTime.now().difference(started);
      expect(
        clock.now().difference(_focus).inSeconds,
        closeTo(elapsed.inSeconds * 30, 60),
      );
      expect(find.textContaining('No recent scans'), findsNothing);

      home.startup.chooseSite('KTBW');
      await waitFor(
        () =>
            home.sources?.activeSite == 'KTBW' &&
            home.sources?.active?.frames.isNotEmpty == true,
        'KTBW',
      );
      expect(find.textContaining('No recent scans'), findsNothing);
      await tester.pump(const Duration(milliseconds: 500));
      await _save(tester, shot, 'build/archive_replay_ktbw.png');

      home.startup.chooseSite('KTLX');
      await waitFor(
        () => '${home.sources?.switchError}'.contains('not in archive event'),
        'KTLX refused',
      );
      expect(home.sources?.activeSite, 'KTBW', reason: 'the picture stays');
      expect(iem.map((url) => url.host).toSet(), {
        'mesonet.agron.iastate.edu',
      }, reason: 'warnings asked of IEM, not NWS');
      await _save(tester, shot, 'build/archive_replay_ktlx.png');

      // Stop the live watches before the binding goes.
      await tester.pumpWidget(const SizedBox());
      warnings.dispose();
    },
    skip: !fetched,
  );
}

Future<void> _save(WidgetTester tester, GlobalKey key, String path) async {
  await tester.pump();
  final boundary =
      key.currentContext!.findRenderObject()! as RenderRepaintBoundary;
  final png = await tester.runAsync(() async {
    final image = await boundary.toImage(pixelRatio: 1);
    try {
      return await image.toByteData(format: ui.ImageByteFormat.png);
    } finally {
      image.dispose();
    }
  });
  File(path)
    ..createSync(recursive: true)
    ..writeAsBytesSync(png!.buffer.asUint8List());
}
