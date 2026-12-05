import 'package:darxen/widgets/radar_geometry.dart';
import 'package:darxen/widgets/radar_viewport.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  const portrait = Size(400, 800);
  const landscape = Size(800, 360);
  const range = 460.0;

  (double, double) centreKm(Size size, Matrix4 view) => RadarGeometry.fromView(
    size,
    range,
    view,
  ).screenToKm(size.center(Offset.zero));

  test('a resize keeps the km scale and the map point at the centre', () {
    final view = viewMatrix(3, const Offset(-500, -900));
    final before = RadarGeometry.fromView(portrait, range, view);
    final after = resizedView(
      view: view,
      oldSize: portrait,
      newSize: landscape,
      maxRangeKm: range,
    );
    final geometry = RadarGeometry.fromView(landscape, range, after);
    expect(geometry.pxPerKm, closeTo(before.pxPerKm, 1e-9));
    final (x0, y0) = centreKm(portrait, view);
    final (x1, y1) = centreKm(landscape, after);
    expect((x1 - x0).abs() + (y1 - y0).abs(), lessThan(1e-9));
  });

  test('resizing back restores the view exactly', () {
    final view = viewMatrix(2.5, const Offset(-120, -340));
    final there = resizedView(
      view: view,
      oldSize: portrait,
      newSize: landscape,
      maxRangeKm: range,
    );
    final back = resizedView(
      view: there,
      oldSize: landscape,
      newSize: portrait,
      maxRangeKm: range,
    );
    for (var i = 0; i < 16; i++) {
      expect(back.storage[i], closeTo(view.storage[i], 1e-9));
    }
  });

  test('the same size changes nothing', () {
    final view = viewMatrix(1.7, const Offset(30, -60));
    final same = resizedView(
      view: view,
      oldSize: portrait,
      newSize: portrait,
      maxRangeKm: range,
    );
    for (var i = 0; i < 16; i++) {
      expect(same.storage[i], closeTo(view.storage[i], 1e-9));
    }
  });
}
