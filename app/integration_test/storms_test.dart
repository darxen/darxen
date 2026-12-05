import 'dart:async';
import 'dart:io';

import 'package:darxen/src/rust/api/annotation.dart';
import 'package:darxen/src/rust/api/live.dart';
import 'package:darxen/src/rust/frb_generated.dart';
import 'package:darxen/src/storm_feed.dart';
import 'package:darxen/widgets/live_radar.dart';
import 'package:darxen/widgets/radar_geometry.dart';
import 'package:darxen/widgets/radar_info_overlay.dart';
import 'package:darxen/widgets/radar_viewport.dart';
import 'package:darxen/widgets/storm_painter.dart';
import 'package:flutter/gestures.dart' show kDoubleTapTimeout;
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:material_ui/material_ui.dart';

/// KTLX, the 2013-05-20 20:20:58Z volume: the Moore tornado.
const _fixtures = '../crates/darxen_core/tests/fixtures/storms';
const _volume = 1369081258;
const _side = 700.0;

/// Watches that hold the fixture of their product, as a live watch's
/// cached window would.
LiveRadarController _watch(String uri, int frameCount) {
  final file = switch (uri.split('/').last) {
    'NST' => 'ktlx-58sti.l3',
    'NHI' => 'ktlx-59hi.l3',
    'NMD' => 'ktlx-141md.l3',
    _ => 'ktlx-61tvs.l3',
  };
  final updates = StreamController<LiveUpdate>();
  updates.add(
    LiveUpdate(
      site: 'KTLX',
      product: uri.split('/').last,
      frames: [
        LiveFrameInfo(
          path: File('$_fixtures/$file').absolute.path,
          scanTimeEpoch: _volume,
          seq: 1,
          cut: FrameCut.unknown,
          sailsIndex: 0,
        ),
      ],
      newFrames: 1,
      nextCheckEpoch: _volume + 300,
      offline: false,
      transport: 'HTTPS',
      transportFallback: false,
      noFrames: false,
    ),
  );
  return LiveRadarController(
    updates.stream,
    frameCount: frameCount,
    onDispose: updates.close,
  );
}

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  setUpAll(() async => RustLib.init());

  testWidgets(
    'the volume\'s storms draw over its frame, open on a tap, and hide with K',
    (tester) async {
      final layer = StormLayer(open: _watch, visible: true)
        ..follow(site: 'KTLX');
      addTearDown(layer.dispose);
      final controller = TransformationController();
      addTearDown(controller.dispose);
      await tester.pumpWidget(
        MaterialApp(
          home: StormScope(
            layer: layer,
            child: RadarInfoShortcuts(
              config: ValueNotifier(defaultAnnotationConfig()),
              child: Center(
                child: SizedBox(
                  width: _side,
                  height: _side,
                  child: RadarViewport(
                    key: const Key('viewport'),
                    filePath: File('$_fixtures/ktlx-n0q.l3').absolute.path,
                    controller: controller,
                    sites: null,
                  ),
                ),
              ),
            ),
          ),
        ),
      );
      final storms = find.byWidgetPredicate(
        (w) => w is CustomPaint && w.painter is StormPainter,
      );
      for (var i = 0; i < 400 && storms.evaluate().isEmpty; i++) {
        await tester.runAsync(
          () => Future<void>.delayed(const Duration(milliseconds: 25)),
        );
        await tester.pump();
      }
      final painter =
          tester.widget<CustomPaint>(storms).painter! as StormPainter;
      expect(painter.scene.volumeEpoch?.toInt(), _volume);
      expect(painter.scene.cells, hasLength(24));
      final m0 = painter.scene.cells.firstWhere((c) => c.id == 'M0');
      expect(m0.severity, 'tvs');

      // Zoomed in on Moore, so the cells are apart; then a tap on M0.
      final viewport = find.byKey(const Key('viewport'));
      tester.state<RadarViewportState>(viewport).showKm(12, m0.xKm, m0.yKm);
      await tester.pump();
      final geometry = RadarGeometry.fromView(
        tester.getSize(viewport),
        painter.maxRangeKm,
        controller.value,
      );
      await tester.tapAt(
        tester.getTopLeft(viewport) + geometry.kmToScreen(m0.xKm + 0.3, m0.yKm),
      );
      await tester.pump(kDoubleTapTimeout + const Duration(milliseconds: 50));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('stormDetails')), findsOneWidget);
      expect(find.text('Storm M0'), findsOneWidget);
      expect(find.text('Tornado vortex signature (TVS)'), findsNWidgets(2));
      final tables = tester
          .widgetList<SelectableText>(find.byType(SelectableText))
          .map((t) => t.data!)
          .join('\n');
      expect(tables, contains('  M0     307/  9   219/ 13     328/  9'));
      Navigator.of(tester.element(find.byKey(const Key('stormDetails')))).pop();
      await tester.pumpAndSettle();

      await tester.sendKeyEvent(LogicalKeyboardKey.keyK);
      await tester.pump();
      expect(storms, findsNothing);
      await tester.sendKeyEvent(LogicalKeyboardKey.keyK);
      await tester.pump();
      expect(storms, findsOneWidget);
    },
  );
}
