import 'dart:ui' as ui;

import 'package:darxen/widgets/radar_geometry.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';

/// What InteractiveViewer produces: screen = scale · canvas + translation.
Matrix4 view(double scale, double tx, double ty) =>
    Matrix4.translationValues(tx, ty, 0)
      ..multiply(Matrix4.diagonal3Values(scale, scale, 1));

void main() {
  test(
    'identity view centres the radar and fits max range to the short side',
    () {
      final g = RadarGeometry.fromView(
        const Size(800, 400),
        200,
        Matrix4.identity(),
      );
      expect(g.origin, const Offset(400, 200));
      expect(g.pxPerKm, 1.0);
      expect(g.rangeRadiusPx, 200);
      expect(
        g.kmToScreen(0, 100),
        const Offset(400, 100),
        reason: 'north is up',
      );
      expect(
        g.kmToScreen(50, 0),
        const Offset(450, 200),
        reason: 'east is right',
      );
    },
  );

  test('zoom and pan scale the mapping about the view matrix', () {
    // Zoom 4× so that the canvas centre (200, 200) lands at screen (100, 100).
    final g = RadarGeometry.fromView(
      const Size(400, 400),
      460,
      view(4, -700, -700),
    );
    expect(g.origin, const Offset(100, 100));
    expect(g.pxPerKm, closeTo(4 * 200 / 460, 1e-12));
    expect(g.kmToScreen(0, -105).dy, closeTo(100 + 105 * 4 * 200 / 460, 1e-9));
  });

  test('screenToKm inverts kmToScreen', () {
    final g = RadarGeometry.fromView(
      const Size(640, 480),
      230,
      view(3.7, -512.5, 88),
    );
    for (final (x, y) in [(0.0, 0.0), (12.5, -40.0), (-230.0, 230.0)]) {
      final (bx, by) = g.screenToKm(g.kmToScreen(x, y));
      expect(bx, closeTo(x, 1e-9));
      expect(by, closeTo(y, 1e-9));
    }
  });

  test('applyKmTransform produces the same mapping on a canvas', () {
    final g = RadarGeometry.fromView(
      const Size(400, 300),
      460,
      view(2.5, -30, 12),
    );
    final recorder = ui.PictureRecorder();
    final canvas = Canvas(recorder);
    g.applyKmTransform(canvas);
    final m = Matrix4.fromFloat64List(canvas.getTransform());
    recorder.endRecording().dispose();

    for (final (x, y) in [(0.0, 0.0), (100.0, 50.0), (-300.0, -10.0)]) {
      final p = MatrixUtils.transformPoint(m, Offset(x, y));
      final expected = g.kmToScreen(x, y);
      expect(p.dx, closeTo(expected.dx, 1e-3)); // canvas matrices are float32
      expect(p.dy, closeTo(expected.dy, 1e-3));
    }
  });

  test('rotation is rejected', () {
    expect(
      () => RadarGeometry.fromView(
        const Size(100, 100),
        10,
        Matrix4.rotationZ(0.3),
      ),
      throwsAssertionError,
    );
  });
}
