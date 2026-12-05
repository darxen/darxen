import 'dart:convert';
import 'dart:io';
import 'dart:math' show min;
import 'dart:ui' as ui;

import 'package:darxen/main.dart';
import 'package:darxen/src/app_prefs.dart';
import 'package:darxen/src/replay.dart';
import 'package:darxen/src/rust/api/annotation.dart';
import 'package:darxen/src/rust/frb_generated.dart';
import 'package:darxen/src/storm_feed.dart';
import 'package:darxen/src/warning_feed.dart';
import 'package:darxen/widgets/radar_info_overlay.dart' show AnnotationConfigEdits;
import 'package:darxen/widgets/radar_viewport.dart';
import 'package:darxen/widgets/site_layer.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:material_ui/material_ui.dart';

/// The app's screenshots of an archived event, run by `tools/screenshots.py`
/// once per event and time (the replay is set once per process):
///
/// ```text
/// flutter test integration_test/screenshots_test.dart -d linux \
///   --dart-define=DARXEN_ARCHIVE=…/archive/ian-2022 \
///   --dart-define=DARXEN_CLOCK=2022-09-28T19:05Z \
///   --dart-define=DARXEN_SHOTS=…/shots.json
/// ```
///
/// `shots.json` lists the shots: `{"shots": [{"name", "site", "product",
/// "zoom", "center_km": [east, north], "size": [w, h], "output",
/// "storms"}]}` (`storms`: draw the storm cells, by default).
/// Without `DARXEN_SHOTS` the test is skipped.
const _shotsFile = String.fromEnvironment('DARXEN_SHOTS');

class _Shot {
  _Shot(Map<String, dynamic> json)
    : name = json['name'] as String,
      site = (json['site'] as String).toUpperCase(),
      product = (json['product'] as String).toUpperCase(),
      zoom = (json['zoom'] as num?)?.toDouble() ?? 1,
      center = [
        for (final v in (json['center_km'] as List?) ?? const [0, 0]) (v as num).toDouble(),
      ],
      size = [for (final v in json['size'] as List) (v as num).toDouble()],
      output = json['output'] as String,
      storms = json['storms'] as bool? ?? true;

  final String name, site, product, output;
  final double zoom;
  final List<double> center, size;
  final bool storms;
}

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  final shots = _shotsFile.isEmpty
      ? const <_Shot>[]
      : [
          for (final s in (jsonDecode(File(_shotsFile).readAsStringSync()) as Map)['shots'] as List)
            _Shot(s as Map<String, dynamic>),
        ];

  testWidgets('screenshots of the replayed event', (tester) async {
    // Tests run a debug build: no DEBUG ribbon in the pictures.
    WidgetsApp.debugAllowBannerOverride = false;
    addTearDown(() => WidgetsApp.debugAllowBannerOverride = true);
    await RustLib.init();
    configureReplay();
    final event = replayEvent;
    expect(event, isNotNull, reason: 'DARXEN_ARCHIVE names an event');
    addTearDown(tester.view.reset);

    Future<void> waitFor(bool Function() done, String what, {int seconds = 60}) async {
      for (var i = 0; i < seconds * 10 && !done(); i++) {
        await tester.runAsync(() => Future<void>.delayed(const Duration(milliseconds: 100)));
        await tester.pump();
      }
      expect(done(), isTrue, reason: what);
    }

    Future<void> settle(Duration time) async {
      await tester.runAsync(() => Future<void>.delayed(time));
      await tester.pump();
    }

    for (final shot in shots) {
      tester.view.physicalSize = Size(shot.size[0], shot.size[1]);
      tester.view.devicePixelRatio = 1;
      final warnings = WarningLayer(WarningFeed(store: RustWarningStore(), iemOnly: true));
      final storms = StormLayer();
      if (!shot.storms) storms.toggle();
      final key = GlobalKey();
      await tester.pumpWidget(
        RepaintBoundary(
          key: key,
          child: DarxenApp(
            // UTC, as `darxen-render --time utc`: the same on every machine.
            config: ValueNotifier(defaultAnnotationConfig().copyWith(time: TimeDisplay.utc)),
            warnings: warnings,
            storms: storms,
            prefs: AppPrefs(MemoryStore({'v1.site': shot.site, 'v1.product': shot.product})),
            siteLookup: SubsetSiteLookup(const FfiSiteLookup(), event!.sites),
          ),
        ),
      );
      final home = tester.state<RadarHomeState>(find.byType(RadarHome));
      await waitFor(
        () =>
            home.sources?.activeSite == shot.site &&
            home.sources?.activeProduct == shot.product &&
            (home.sources?.active?.frames.isNotEmpty ?? false),
        '${shot.name}: ${shot.site} ${shot.product}',
      );
      final radar = find.byWidgetPredicate((w) => w is RadarViewport && w.filePath != null);
      await waitFor(() => radar.evaluate().isNotEmpty, '${shot.name}: the radar view');
      // The sweep decodes and uploads; the warnings for the loop arrive.
      await settle(const Duration(seconds: 1));
      // Again once the rest of the loop is in: a late first frame or a
      // recentring glide can move the view.
      // The same km per pixel as darxen-render's whole picture: the radar
      // view is the window less the toolbar and the loop's controls.
      final zoom = shot.zoom * shot.size.reduce(min) / tester.getSize(radar).shortestSide;
      for (var i = 0; i < 2; i++) {
        tester.state<RadarViewportState>(radar).showKm(zoom, shot.center[0], shot.center[1]);
        await settle(const Duration(seconds: 1));
      }
      await waitFor(() => warnings.feed.revision.value > 0, '${shot.name}: warnings', seconds: 30);
      // The storm cells of the shown scan, when its radar publishes them
      // (not a TDWR) and the archive has them: not required.
      final shown = home.sources?.active?.frames.lastOrNull?.scanTimeEpoch.toInt();
      for (var i = 0; i < 150 && shown != null && storms.available && storms.sceneFor(shown) == null; i++) {
        await settle(const Duration(milliseconds: 100));
      }
      await settle(const Duration(milliseconds: 500));
      await _save(tester, key, shot.output);
      // ignore: avoid_print
      print('${shot.name} → ${shot.output}');
      await tester.pumpWidget(const SizedBox());
      warnings.dispose();
      storms.dispose();
    }
  }, skip: shots.isEmpty);
}

Future<void> _save(WidgetTester tester, GlobalKey key, String path) async {
  await tester.pump();
  final boundary = key.currentContext!.findRenderObject()! as RenderRepaintBoundary;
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
