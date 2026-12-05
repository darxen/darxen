import 'dart:convert';
import 'dart:io';
import 'dart:math' show min;
import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:darxen/main.dart';
import 'package:darxen/src/app_prefs.dart';
import 'package:darxen/src/replay.dart';
import 'package:darxen/src/rust/api/annotation.dart';
import 'package:darxen/src/rust/frb_generated.dart';
import 'package:darxen/src/storm_feed.dart';
import 'package:darxen/src/warning_feed.dart';
import 'package:darxen/widgets/radar_info_overlay.dart'
    show AnnotationConfigEdits;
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
/// "zoom", "center_km": [east, north], "size": [w, h], "dpr", "insets":
/// [top, bottom], "output", "storms"}]}`. `size` is in physical pixels,
/// `dpr` the device pixel ratio (1 by default), `insets` the status and
/// navigation bars in logical pixels (none by default), and `storms` whether
/// to draw the storm cells (by default).
///
/// On Android, where the phone can't read the host's files, the script runs
/// `flutter drive --driver test_driver/screenshots.dart` with the same JSON
/// inline, base64-encoded, as `DARXEN_SHOTS_JSON`. The pictures go back to
/// the host through `reportData`, and the driver writes them to `output`.
/// Without either define the test is skipped.
const _shotsFile = String.fromEnvironment('DARXEN_SHOTS');
const _shotsJson = String.fromEnvironment('DARXEN_SHOTS_JSON');

class _Shot {
  _Shot(Map<String, dynamic> json)
    : name = json['name'] as String,
      site = (json['site'] as String).toUpperCase(),
      product = (json['product'] as String).toUpperCase(),
      zoom = (json['zoom'] as num?)?.toDouble() ?? 1,
      center = [
        for (final v in (json['center_km'] as List?) ?? const [0, 0])
          (v as num).toDouble(),
      ],
      size = [for (final v in json['size'] as List) (v as num).toDouble()],
      dpr = (json['dpr'] as num?)?.toDouble() ?? 1,
      insets = [
        for (final v in (json['insets'] as List?) ?? const [0, 0])
          (v as num).toDouble(),
      ],
      output = json['output'] as String,
      storms = json['storms'] as bool? ?? true;

  final String name, site, product, output;
  final double zoom, dpr;
  final List<double> center, size, insets;
  final bool storms;
}

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  final listing = _shotsJson.isNotEmpty
      ? utf8.decode(base64Decode(_shotsJson))
      : _shotsFile.isNotEmpty
      ? File(_shotsFile).readAsStringSync()
      : null;
  final shots = listing == null
      ? const <_Shot>[]
      : [
          for (final s in (jsonDecode(listing) as Map)['shots'] as List)
            _Shot(s as Map<String, dynamic>),
        ];
  // Android: the pictures, by output path, for the driver to write.
  final pictures = <String, String>{};

  testWidgets('screenshots of the replayed event', (tester) async {
    // Desktop runs are debug builds: no DEBUG ribbon in the pictures.
    WidgetsApp.debugAllowBannerOverride = false;
    addTearDown(() => WidgetsApp.debugAllowBannerOverride = true);
    await RustLib.init();
    configureReplay();
    final event = replayEvent;
    expect(event, isNotNull, reason: 'DARXEN_ARCHIVE names an event');
    addTearDown(tester.view.reset);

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

    Future<void> settle(Duration time) async {
      await tester.runAsync(() => Future<void>.delayed(time));
      await tester.pump();
    }

    for (final shot in shots) {
      tester.view.physicalSize = Size(shot.size[0], shot.size[1]);
      tester.view.devicePixelRatio = shot.dpr;
      // The status and navigation bars, so `SafeArea` lays out as on a phone.
      final bars = FakeViewPadding(
        top: shot.insets[0] * shot.dpr,
        bottom: shot.insets[1] * shot.dpr,
      );
      tester.view.padding = bars;
      tester.view.viewPadding = bars;
      final warnings = WarningLayer(
        WarningFeed(store: RustWarningStore(), iemOnly: true),
      );
      final storms = StormLayer(visible: shot.storms);
      final key = GlobalKey();
      await tester.pumpWidget(
        RepaintBoundary(
          key: key,
          child: DarxenApp(
            // UTC, as `darxen-render --time utc`: the same on every machine.
            config: ValueNotifier(
              defaultAnnotationConfig().copyWith(time: TimeDisplay.utc),
            ),
            warnings: warnings,
            storms: storms,
            prefs: AppPrefs(
              MemoryStore({'v1.site': shot.site, 'v1.product': shot.product}),
            ),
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
      final radar = find.byWidgetPredicate(
        (w) => w is RadarViewport && w.filePath != null,
      );
      await waitFor(
        () => radar.evaluate().isNotEmpty,
        '${shot.name}: the radar view',
      );
      // The sweep decodes and uploads; the warnings for the loop arrive.
      await settle(const Duration(seconds: 1));
      // Again once the rest of the loop is in: a late first frame or a
      // recentring glide can move the view.
      // The same km per pixel as darxen-render's whole picture: the radar
      // view is the window less the toolbar and the loop's controls.
      final zoom =
          shot.zoom *
          shot.size.reduce(min) /
          shot.dpr /
          tester.getSize(radar).shortestSide;
      for (var i = 0; i < 2; i++) {
        tester
            .state<RadarViewportState>(radar)
            .showKm(zoom, shot.center[0], shot.center[1]);
        await settle(const Duration(seconds: 1));
      }
      await waitFor(
        () => warnings.feed.revision.value > 0,
        '${shot.name}: warnings',
        seconds: 30,
      );
      // The storm cells of the shown scan, when its radar publishes them
      // (not a TDWR) and the archive has them: not required.
      final shown = home.sources?.active?.frames.lastOrNull?.scanTimeEpoch
          .toInt();
      for (
        var i = 0;
        i < 150 &&
            shown != null &&
            storms.available &&
            storms.sceneFor(shown) == null;
        i++
      ) {
        await settle(const Duration(milliseconds: 100));
      }
      await settle(const Duration(milliseconds: 500));
      final png = await _encode(tester, key, shot.dpr);
      if (Platform.isAndroid) {
        pictures[shot.output] = base64Encode(png);
        IntegrationTestWidgetsFlutterBinding.instance.reportData = {
          'screenshots': pictures,
        };
      } else {
        File(shot.output)
          ..createSync(recursive: true)
          ..writeAsBytesSync(png);
      }
      // ignore: avoid_print
      print('${shot.name} → ${shot.output}');
      await tester.pumpWidget(const SizedBox());
      warnings.dispose();
      storms.dispose();
    }
  }, skip: shots.isEmpty);
}

/// The picture under [key] as a PNG, at [dpr] physical pixels per logical one.
Future<Uint8List> _encode(
  WidgetTester tester,
  GlobalKey key,
  double dpr,
) async {
  await tester.pump();
  final boundary =
      key.currentContext!.findRenderObject()! as RenderRepaintBoundary;
  final png = await tester.runAsync(() async {
    final image = await boundary.toImage(pixelRatio: dpr);
    try {
      return await image.toByteData(format: ui.ImageByteFormat.png);
    } finally {
      image.dispose();
    }
  });
  return png!.buffer.asUint8List();
}
