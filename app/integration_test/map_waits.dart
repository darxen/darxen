import 'package:darxen/widgets/city_painter.dart';
import 'package:darxen/widgets/overlay_painter.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';

/// Pumps until the map on screen has its cities, if any, and every line layer has a
/// level of detail: they load after the map first shows, the hidden ones
/// last.
Future<void> waitForMap(WidgetTester tester) async {
  bool loaded() {
    final painters = [
      for (final paint in tester.widgetList<CustomPaint>(
        find.byType(CustomPaint),
      ))
        paint.painter,
    ];
    final maps = painters.whereType<OverlayPainter>();
    final cities = painters.whereType<CityPainter>();
    return maps.isNotEmpty &&
        cities.every((p) => p.layer.cities.isNotEmpty) &&
        maps.every((p) => p.overlays.every((o) => o.loadedLevels.isNotEmpty));
  }

  for (var i = 0; i < 800 && !loaded(); i++) {
    await tester.runAsync(
      () => Future<void>.delayed(const Duration(milliseconds: 25)),
    );
    await tester.pump();
  }
  expect(loaded(), isTrue, reason: 'the map never finished loading');
  await tester.pump(); // draws the last of it
}
