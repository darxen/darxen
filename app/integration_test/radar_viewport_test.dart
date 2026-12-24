import 'dart:io';
import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:darxen/src/rust/frb_generated.dart';
import 'package:darxen/widgets/overlay_painter.dart';
import 'package:darxen/widgets/radar_geometry.dart';
import 'package:darxen/widgets/radar_view.dart';
import 'package:darxen/widgets/radar_viewport.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';

import '../test/segment_grids.dart';

const _p94Fixture = '../crates/darxen_core/tests/fixtures/p94r0-sample.sn';
const _side = 400.0;
const _mockRangeKm = 460.0; // mock_radar_frame: 460 bins × 1 km

/// A vertical red line at x = 105 km from y = −20 to +20 km. It crosses the
/// mock frame's 72.5 dBZ marker ring (bins 100–109) on the east spoke, where the
/// radar itself is transparent.
final _redLine = overlayOf(
  const OverlayStyle(asset: 'unused', color: Color(0xFFFF0000), strokeWidth: 3),
  Float32List.fromList([105, -20, 105, 20]),
);

Matrix4 _view(double scale, double tx, double ty) =>
    Matrix4.translationValues(tx, ty, 0)
      ..multiply(Matrix4.diagonal3Values(scale, scale, 1));

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  setUpAll(() async => RustLib.init());

  group('shared projection under zoom', () {
    for (final (name, matrix) in [
      ('identity', Matrix4.identity()),
      ('4x zoom + pan', _view(4, -700, -700)),
    ]) {
      testWidgets('radar and overlay align: $name', (tester) async {
        final controller = TransformationController(matrix);
        final key = await _pumpStack(tester, controller);
        final px = await _capture(tester, key);
        final g = RadarGeometry.fromView(
          const Size(_side, _side),
          _mockRangeKm,
          matrix,
        );

        // Shader: the purple marker ring 105 km due south.
        final south = g.kmToScreen(0, -105);
        expect(
          _at(px, south),
          _near([0x98, 0x54, 0xC6, 0xFF]),
          reason: 'ring at $south',
        );

        // Overlay: red line 105 km due east, exactly where the geometry says.
        final east = g.kmToScreen(105, 0);
        expect(
          _at(px, east),
          _near([0xFF, 0x00, 0x00, 0xFF]),
          reason: 'line at $east',
        );

        // Beside the line, still on the ring: r ≈ 103.1 km, azimuth ≈ 112.8°.
        final ringBeside = g.kmToScreen(95, -40);
        expect(
          _at(px, ringBeside),
          _near([0x98, 0x54, 0xC6, 0xFF]),
          reason: 'ring at $ringBeside',
        );
      });
    }

    testWidgets('overlay line width is constant in screen pixels', (
      tester,
    ) async {
      Future<int> widthAt(Matrix4 matrix) async {
        final controller = TransformationController(matrix);
        // Overlay only: the mock radar has red 50–60 dBZ bands of its own.
        final key = await _pumpStack(tester, controller, radar: false);
        final px = await _capture(tester, key);
        final g = RadarGeometry.fromView(
          const Size(_side, _side),
          _mockRangeKm,
          matrix,
        );
        final row = g.kmToScreen(105, 10).dy.round();
        var red = 0;
        for (var x = 0; x < _side; x++) {
          final p = _at(px, Offset(x.toDouble(), row.toDouble()));
          if (p[0] > 128 && p[1] < 64 && p[2] < 64) red++;
        }
        return red;
      }

      final atOne = await widthAt(Matrix4.identity());
      final atFour = await widthAt(_view(4, -700, -700));
      // 20×, panned so km (105, 10) sits near the canvas centre:
      // 200 = 20·200 + tx + 105·(20·200/460)  →  tx ≈ −4713; likewise ty ≈ −3713.
      final atTwenty = await widthAt(_view(20, -4713, -3713));
      expect(atOne, inInclusiveRange(2, 4), reason: '3 px stroke');
      expect(atFour, atOne, reason: 'zoom must not thicken lines');
      expect(atTwenty, atOne, reason: 'zoom must not thicken lines');
    });
  });

  group('RadarViewport gestures', () {
    testWidgets('drag pans the view', (tester) async {
      final controller = await _pumpViewport(tester);
      await tester.drag(find.byType(RadarViewport), const Offset(80, 40));
      await tester.pumpAndSettle();
      final t = controller.value.getTranslation();
      expect(controller.value.getMaxScaleOnAxis(), closeTo(1, 1e-9));
      expect(t.x, greaterThan(40));
      expect(t.y, greaterThan(15));
    });

    testWidgets('only the Back and Forward mouse buttons don\'t pan', (
      tester,
    ) async {
      final controller = await _pumpViewport(tester);
      for (final button in [kBackMouseButton, kForwardMouseButton]) {
        await tester.drag(
          find.byType(RadarViewport),
          const Offset(80, 40),
          kind: PointerDeviceKind.mouse,
          buttons: button,
        );
        await tester.pump();
        expect(controller.value, Matrix4.identity(), reason: 'button $button');
      }
      await tester.drag(
        find.byType(RadarViewport),
        const Offset(80, 40),
        kind: PointerDeviceKind.mouse,
      );
      await tester.pump();
      expect(controller.value, isNot(Matrix4.identity()));
    });

    testWidgets('pinch zooms and is clamped to [6000 km across, 100]', (
      tester,
    ) async {
      final controller = await _pumpViewport(tester);

      // The recognizer re-bases its span after the touch slop, so a 100 → 300 px
      // spread yields somewhat under 3×.
      await _pinch(tester, from: 100, to: 300);
      expect(controller.value.getMaxScaleOnAxis(), inExclusiveRange(2.0, 3.01));

      for (var i = 0; i < 4; i++) {
        await _pinch(tester, from: 10, to: 390);
      }
      expect(
        controller.value.getMaxScaleOnAxis(),
        closeTo(100, 1e-6),
        reason: 'max scale',
      );

      for (var i = 0; i < 4; i++) {
        await _pinch(tester, from: 390, to: 10);
      }
      expect(
        controller.value.getMaxScaleOnAxis(),
        closeTo(RadarViewport.minScaleForRange(_mockRangeKm), 1e-6),
        reason: 'min scale: 6000 km across the shorter side',
      );
    });

    testWidgets('mouse wheel zooms', (tester) async {
      final controller = await _pumpViewport(tester);
      final pointer = TestPointer(1, PointerDeviceKind.mouse);
      final centre = tester.getCenter(find.byType(RadarViewport));
      await tester.sendEventToBinding(pointer.hover(centre));
      await tester.sendEventToBinding(pointer.scroll(const Offset(0, -200)));
      await tester.pumpAndSettle();
      expect(controller.value.getMaxScaleOnAxis(), greaterThan(1.1));
    });

    testWidgets('a fast drag keeps gliding after release', (tester) async {
      final controller = await _pumpViewport(tester);
      await tester.fling(
        find.byType(RadarViewport),
        const Offset(120, 0),
        1500,
      );
      final atRelease = controller.value.getTranslation().x;
      await tester.pump(const Duration(milliseconds: 100));
      await tester.pump(const Duration(milliseconds: 100));
      expect(controller.value.getTranslation().x, greaterThan(atRelease + 5));
      await tester.pumpAndSettle();
    });

    // Regression: InteractiveViewer's fling kept overwriting the translation
    // after a wheel zoom, so the zoom did not stay anchored at the cursor.
    testWidgets('wheel zoom during a fling stays anchored at the cursor', (
      tester,
    ) async {
      final controller = await _pumpViewport(tester);
      final origin = tester.getTopLeft(find.byType(RadarViewport));
      await tester.fling(
        find.byType(RadarViewport),
        const Offset(150, 60),
        2000,
      );
      await tester.pump(const Duration(milliseconds: 16));

      const cursor = Offset(300, 120); // viewport-local
      Offset sceneUnderCursor() {
        final m = controller.value;
        final s = m.getMaxScaleOnAxis();
        final t = m.getTranslation();
        return Offset((cursor.dx - t.x) / s, (cursor.dy - t.y) / s);
      }

      final before = sceneUnderCursor();
      final pointer = TestPointer(2, PointerDeviceKind.mouse);
      await tester.sendEventToBinding(pointer.hover(origin + cursor));
      await tester.sendEventToBinding(pointer.scroll(const Offset(0, -300)));
      final zoomed = controller.value.getMaxScaleOnAxis();
      expect(zoomed, greaterThan(4));

      // Let any leftover fling run; nothing may move the view any more.
      for (var i = 0; i < 20; i++) {
        await tester.pump(const Duration(milliseconds: 16));
      }
      await tester.pumpAndSettle();
      final after = sceneUnderCursor();
      expect(controller.value.getMaxScaleOnAxis(), zoomed);
      expect(
        (after - before).distance,
        lessThan(1e-6),
        reason: 'scene point under cursor moved from $before to $after',
      );
    });

    testWidgets('double-tap animates back to the full-range view', (
      tester,
    ) async {
      // A long reset so intermediate frames exist even at a low frame rate.
      final controller = await _pumpViewport(
        tester,
        resetDuration: const Duration(seconds: 3),
      );
      controller.value = _view(6, -900, -500);
      await tester.pump();

      final scales = <double>[];
      controller.addListener(
        () => scales.add(controller.value.getMaxScaleOnAxis()),
      );

      // Wait real time between the taps without pumping a frame: the
      // double-tap window is a wall-clock 300 ms, and a frame can take far
      // longer when the display is off (no vsync).
      final centre = tester.getCenter(find.byType(RadarViewport));
      await tester.tapAt(centre);
      await tester.runAsync(
        () => Future<void>.delayed(const Duration(milliseconds: 80)),
      );
      await tester.tapAt(centre);
      await tester.pumpAndSettle();

      expect(controller.value, Matrix4.identity());
      final intermediate = scales.where(
        (s) => s > 1.0 + 1e-6 && s < 6.0 - 1e-6,
      );
      expect(
        intermediate,
        isNotEmpty,
        reason: 'reset should animate, got $scales',
      );
    });
  });

  testWidgets(
    'rotating keeps the map point at the centre and the scale; rotating back restores the view',
    (tester) async {
      final controller = TransformationController();
      final size = ValueNotifier(const Size(300, 520));
      await tester.pumpWidget(
        Align(
          alignment: Alignment.topLeft,
          child: ValueListenableBuilder(
            valueListenable: size,
            builder: (context, s, child) =>
                SizedBox.fromSize(size: s, child: child),
            child: RadarViewport(filePath: 'mock://', controller: controller),
          ),
        ),
      );
      await _waitForRadar(tester);
      // Zoomed in and panned off the radar.
      controller.value = viewMatrix(3, const Offset(-420, -610));
      await tester.pump();
      final portraitView = controller.value.clone();

      (double, double) centreKm() {
        final s = size.value;
        return RadarGeometry.fromView(
          s,
          _mockRangeKm,
          controller.value,
        ).screenToKm(s.center(Offset.zero));
      }

      double pxPerKm() => RadarGeometry.fromView(
        size.value,
        _mockRangeKm,
        controller.value,
      ).pxPerKm;
      final (x0, y0) = centreKm();
      final scale0 = pxPerKm();

      size.value = const Size(520, 300);
      await tester.pump();
      final (x1, y1) = centreKm();
      expect(pxPerKm(), closeTo(scale0, 1e-9));
      expect(
        (x1 - x0).abs() + (y1 - y0).abs(),
        lessThan(1e-6),
        reason: 'the same place at the centre',
      );

      size.value = const Size(300, 520);
      await tester.pump();
      for (var i = 0; i < 16; i++) {
        expect(
          controller.value.storage[i],
          closeTo(portraitView.storage[i], 1e-6),
        );
      }
    },
  );

  testWidgets('swapping controllers moves gestures to the new one', (
    tester,
  ) async {
    final first = TransformationController();
    final second = TransformationController();
    Future<void> show(TransformationController? controller) =>
        tester.pumpWidget(
          Center(
            child: SizedBox(
              width: _side,
              height: _side,
              child: RadarViewport(filePath: 'mock://', controller: controller),
            ),
          ),
        );

    await show(first);
    await _waitForRadar(tester);
    // Start a fling on the first controller, then swap mid-flight.
    await tester.fling(find.byType(RadarViewport), const Offset(100, 0), 2000);
    await tester.pump(const Duration(milliseconds: 16));
    await show(second);
    final frozen = first.value.clone();
    await tester.pump(const Duration(milliseconds: 100));
    expect(first.value, frozen, reason: 'the swap stopped the old fling');

    await tester.drag(find.byType(RadarViewport), const Offset(40, 30));
    await tester.pumpAndSettle();
    expect(first.value, frozen);
    expect(
      second.value.getTranslation().x,
      isNot(0.0),
      reason: 'gestures drive the new controller',
    );

    // Internal controller, then back to an external one: no leaks or errors.
    await show(null);
    await tester.drag(find.byType(RadarViewport), const Offset(10, 10));
    await show(second);
    await tester.pumpAndSettle();
    expect(tester.takeException(), isNull);
  });

  testWidgets('renders zoomed KTBW P94 with overlays', (tester) async {
    final file = File(_p94Fixture).absolute;
    final key = GlobalKey();
    // 5× on the storms south-east of Tampa (~ +170 km E, −200 km S).
    final g0 = RadarGeometry.fromView(
      const Size(600, 600),
      _mockRangeKm,
      Matrix4.identity(),
    );
    final target = g0.kmToScreen(170, -200);
    final controller = TransformationController(
      _view(5, 300 - 5 * target.dx, 300 - 5 * target.dy),
    );
    await tester.pumpWidget(
      Center(
        child: RepaintBoundary(
          key: key,
          child: SizedBox(
            width: 600,
            height: 600,
            child: ColoredBox(
              color: const Color(0xFF101418),
              child: RadarViewport(
                filePath: file.path,
                controller: controller,
                overlays: const [
                  OverlayStyle(
                    asset: 'assets/shapefiles/counties.shp',
                    color: Color(0x7FB3B3B3),
                    strokeWidth: 0.75,
                  ),
                  OverlayStyle(
                    asset: 'assets/shapefiles/states.shp',
                    color: Color(0xFFFFFFFF),
                    strokeWidth: 1.5,
                  ),
                ],
              ),
            ),
          ),
        ),
      ),
    );
    await _waitForRadar(tester);
    final png = await _capture(tester, key, ui.ImageByteFormat.png);
    final out = File('build/radar_p94_zoom5.png')..createSync(recursive: true);
    out.writeAsBytesSync(png.buffer.asUint8List());
    debugPrint('wrote ${out.absolute.path}');
  });
}

// ---------------------------------------------------------------------------

Future<GlobalKey> _pumpStack(
  WidgetTester tester,
  TransformationController controller, {
  bool radar = true,
}) async {
  final key = GlobalKey();
  await tester.pumpWidget(
    Center(
      child: RepaintBoundary(
        key: key,
        child: SizedBox(
          width: _side,
          height: _side,
          child: Stack(
            fit: StackFit.expand,
            alignment: Alignment.topLeft,
            children: [
              if (radar) RadarView('mock://', view: controller),
              CustomPaint(
                painter: OverlayPainter(
                  overlays: [_redLine],
                  maxRangeKm: _mockRangeKm,
                  view: controller,
                ),
              ),
            ],
          ),
        ),
      ),
    ),
  );
  if (radar) {
    await _waitForRadar(tester);
  } else {
    await tester.pump();
  }
  return key;
}

Future<TransformationController> _pumpViewport(
  WidgetTester tester, {
  Duration resetDuration = const Duration(milliseconds: 250),
}) async {
  final controller = TransformationController();
  await tester.pumpWidget(
    Center(
      child: SizedBox(
        width: _side,
        height: _side,
        child: RadarViewport(
          filePath: 'mock://',
          controller: controller,
          resetDuration: resetDuration,
        ),
      ),
    ),
  );
  await _waitForRadar(tester);
  return controller;
}

/// Two-finger horizontal pinch about the viewport centre, finger spacing
/// [from] → [to] logical pixels.
Future<void> _pinch(
  WidgetTester tester, {
  required double from,
  required double to,
}) async {
  final c = tester.getCenter(find.byType(RadarViewport));
  final a = await tester.startGesture(c - Offset(from / 2, 0), pointer: 11);
  final b = await tester.startGesture(c + Offset(from / 2, 0), pointer: 12);
  const steps = 20;
  final step = Offset((to - from) / 2 / steps, 0);
  for (var i = 0; i < steps; i++) {
    await a.moveBy(-step, timeStamp: Duration(milliseconds: 16 * i));
    await b.moveBy(step, timeStamp: Duration(milliseconds: 16 * i));
    await tester.pump(const Duration(milliseconds: 16));
  }
  await tester.pump(
    const Duration(milliseconds: 200),
  ); // come to rest: no fling
  await a.up();
  await b.up();
  await tester.pumpAndSettle();
}

Future<void> _waitForRadar(WidgetTester tester) async {
  final painted = find.byWidgetPredicate(
    (w) => w is CustomPaint && w.painter is RadarPainter,
  );
  for (var i = 0; i < 400 && painted.evaluate().isEmpty; i++) {
    await tester.runAsync(
      () => Future<void>.delayed(const Duration(milliseconds: 25)),
    );
    await tester.pump();
  }
  expect(painted, findsOneWidget, reason: 'radar layer never loaded');
  await tester.pump();
}

Future<ByteData> _capture(
  WidgetTester tester,
  GlobalKey key, [
  ui.ImageByteFormat format = ui.ImageByteFormat.rawStraightRgba,
]) async {
  final boundary =
      key.currentContext!.findRenderObject()! as RenderRepaintBoundary;
  final data = await tester.runAsync(() async {
    final image = await boundary.toImage(pixelRatio: 1);
    try {
      return await image.toByteData(format: format);
    } finally {
      image.dispose();
    }
  });
  return data!;
}

List<int> _at(ByteData data, Offset p) {
  final i = (p.dy.floor() * _side.toInt() + p.dx.floor()) * 4;
  return data.buffer.asUint8List(i, 4).toList();
}

Matcher _near(List<int> rgba) => predicate<List<int>>(
  (p) => List.generate(4, (i) => (p[i] - rgba[i]).abs() <= 3).every((ok) => ok),
  'within ±3 of $rgba',
);
