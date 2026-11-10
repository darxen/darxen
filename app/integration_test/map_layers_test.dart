import 'dart:io';
import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:darxen/src/rust/frb_generated.dart';
import 'package:darxen/widgets/city_painter.dart';
import 'package:darxen/widgets/overlay_painter.dart';
import 'package:darxen/widgets/radar_geometry.dart';
import 'package:darxen/widgets/radar_view.dart';
import 'package:darxen/widgets/radar_viewport.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';

const _p94Fixture = '../crates/darxen_core/tests/fixtures/p94r0-sample.sn';
const _tdwrFixture = '../crates/darxen_core/tests/fixtures/tdwr-base-48nmi-sample.last';
const _side = 700.0;

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  setUpAll(() async => RustLib.init());

  for (final (name, zoom, focusKm) in [
    ('full_range', 1.0, (0.0, 0.0)),
    ('tampa_bay_x6', 6.0, (-10.0, 20.0)),
  ]) {
    testWidgets('renders the standard map stack: $name', (tester) async {
      final key = GlobalKey();
      final controller = TransformationController(_centreOn(zoom, focusKm));
      final stopwatch = Stopwatch()..start();
      await tester.pumpWidget(
        Center(
          child: RepaintBoundary(
            key: key,
            child: SizedBox(
              width: _side,
              height: _side,
              child: ColoredBox(
                color: const Color(0xFF101418),
                child: RadarViewport(
                  filePath: File(_p94Fixture).absolute.path,
                  controller: controller,
                ),
              ),
            ),
          ),
        ),
      );
      await _waitFor<CityPainter>(tester);
      stopwatch.stop();

      final overlays = tester
          .widgetList<CustomPaint>(find.byType(CustomPaint))
          .map((w) => w.painter)
          .whereType<OverlayPainter>()
          .single
          .overlays;
      expect(overlays.map((o) => o.style.asset.split('/').last),
          ['rivers.shp', 'highways.shp', 'counties.shp', 'states.shp'],
          reason: 'z-order: rivers → highways → counties → states');
      for (final o in overlays) {
        expect(o.segments, isNotEmpty, reason: '${o.style.asset} has lines near KTBW');
      }

      final png = await _capture(tester, key);
      final out = File('build/map_layers_$name.png')..createSync(recursive: true);
      out.writeAsBytesSync(png.buffer.asUint8List());
      debugPrint('wrote ${out.absolute.path}; stack loaded in ${stopwatch.elapsedMilliseconds} ms');
    });
  }

  testWidgets('a new sweep from the same site keeps the projected map', (tester) async {
    Future<void> show(String path) => tester.pumpWidget(
          Center(
            child: SizedBox(
              width: _side,
              height: _side,
              child: RadarViewport(filePath: path),
            ),
          ),
        );
    T painter<T extends CustomPainter>() => tester
        .widgetList<CustomPaint>(find.byType(CustomPaint))
        .map((w) => w.painter)
        .whereType<T>()
        .single;

    // The mock frame is placed at KTBW with a 460 km range, like the P94 file.
    await show('mock://');
    await _waitFor<CityPainter>(tester);
    final overlays = painter<OverlayPainter>().overlays;
    final cities = painter<CityPainter>().layer;
    final mockSweep = painter<RadarPainter>().sweep;

    await show(File(_p94Fixture).absolute.path);
    await _waitUntil(tester, () => painter<RadarPainter>().sweep.frame.siteId == 'TBW');
    expect(identical(painter<RadarPainter>().sweep, mockSweep), isFalse, reason: 'new sweep');
    expect(identical(painter<OverlayPainter>().overlays, overlays), isTrue,
        reason: 'same site and range: map layers are reused, not re-projected');
    expect(identical(painter<CityPainter>().layer, cities), isTrue);

    // TDWR TPA is a different site with a much shorter range.
    await show(File(_tdwrFixture).absolute.path);
    await _waitUntil(tester, () => painter<RadarPainter>().sweep.frame.siteId == 'TPA');
    expect(identical(painter<OverlayPainter>().overlays, overlays), isFalse);
    expect(painter<OverlayPainter>().maxRangeKm, painter<RadarPainter>().sweep.frame.maxRangeKm);
  });
}

Future<void> _waitUntil(WidgetTester tester, bool Function() condition) async {
  for (var i = 0; i < 800; i++) {
    try {
      if (condition()) break;
    } on StateError {
      // A painter is momentarily absent.
    }
    await tester.runAsync(() => Future<void>.delayed(const Duration(milliseconds: 25)));
    await tester.pump();
  }
  expect(condition(), isTrue, reason: 'condition never became true');
}

/// View that puts radar-relative [focusKm] at the canvas centre at [zoom].
Matrix4 _centreOn(double zoom, (double, double) focusKm) {
  final base = RadarGeometry.fromView(const Size(_side, _side), 460, Matrix4.identity());
  final p = base.kmToScreen(focusKm.$1, focusKm.$2);
  return Matrix4.translationValues(_side / 2 - zoom * p.dx, _side / 2 - zoom * p.dy, 0)
    ..multiply(Matrix4.diagonal3Values(zoom, zoom, zoom));
}

Future<void> _waitFor<T extends CustomPainter>(WidgetTester tester) async {
  final painted = find.byWidgetPredicate((w) => w is CustomPaint && w.painter is T);
  for (var i = 0; i < 800 && painted.evaluate().isEmpty; i++) {
    await tester.runAsync(() => Future<void>.delayed(const Duration(milliseconds: 25)));
    await tester.pump();
  }
  expect(painted, findsOneWidget, reason: '$T never appeared');
  expect(find.byType(RadarView), findsOneWidget);
  await tester.pump();
}

Future<ByteData> _capture(WidgetTester tester, GlobalKey key) async {
  final boundary = key.currentContext!.findRenderObject()! as RenderRepaintBoundary;
  final data = await tester.runAsync(() async {
    final image = await boundary.toImage(pixelRatio: 1);
    try {
      return await image.toByteData(format: ui.ImageByteFormat.png);
    } finally {
      image.dispose();
    }
  });
  return data!;
}
