import 'dart:io';
import 'dart:math' as math;
import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:darxen/src/rust/api/overlay.dart';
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
const _tdwrFixture =
    '../crates/darxen_core/tests/fixtures/tdwr-base-48nmi-sample.last';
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
      expect(overlays.map((o) => o.style.asset.split('/').last), [
        'rivers.shp',
        'counties.shp',
        'highways.shp',
        'states.shp',
      ], reason: 'z-order: rivers → counties → highways → states');
      for (final o in overlays) {
        expect(
          o.segmentsFor(
            RadarGeometry.fromView(
              const Size(_side, _side),
              460,
              controller.value,
            ),
            const Size(_side, _side),
          ),
          o.style.visibleAt(_side / 920 * controller.value.storage[0])
              ? isNotEmpty
              : anything,
          reason: '${o.style.asset} has lines near KTBW',
        );
      }

      final png = await _capture(tester, key);
      final out = File('build/map_layers_$name.png')
        ..createSync(recursive: true);
      out.writeAsBytesSync(png.buffer.asUint8List());
      debugPrint(
        'wrote ${out.absolute.path}; stack loaded in ${stopwatch.elapsedMilliseconds} ms',
      );
    });
  }

  testWidgets('a new sweep from the same site keeps the projected map', (
    tester,
  ) async {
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
    await _waitUntil(
      tester,
      () => painter<RadarPainter>().sweep.frame.siteId == 'TBW',
    );
    expect(
      identical(painter<RadarPainter>().sweep, mockSweep),
      isFalse,
      reason: 'new sweep',
    );
    expect(
      identical(painter<OverlayPainter>().overlays, overlays),
      isTrue,
      reason: 'same site: map layers are reused, not re-projected',
    );
    expect(identical(painter<CityPainter>().layer, cities), isTrue);

    // TDWR TPA is a different site with a much shorter range.
    await show(File(_tdwrFixture).absolute.path);
    await _waitUntil(
      tester,
      () => painter<RadarPainter>().sweep.frame.siteId == 'TPA',
    );
    expect(identical(painter<OverlayPainter>().overlays, overlays), isFalse);
    // Every layer measures the scale against the viewport's range (the
    // first frame's, 460 km), not the TDWR's 89 km: the zoom carries over
    // and the layers stay aligned.
    expect(painter<RadarPainter>().sweep.frame.maxRangeKm, lessThan(100));
    expect(painter<RadarPainter>().viewRangeKm, 460);
    expect(
      painter<OverlayPainter>().maxRangeKm,
      painter<RadarPainter>().viewRangeKm,
    );
    expect(
      painter<CityPainter>().maxRangeKm,
      painter<RadarPainter>().viewRangeKm,
    );
  });

  _mapExtentTests();
}

void _mapExtentTests() {
  testWidgets('the Dart detail levels match Rust\'s', (tester) async {
    expect(lodTolerancesKm, defaultLodTolerancesKm());
  });

  testWidgets(
    'zoomed all the way out, state lines fill the canvas; paint stays fast',
    (tester) async {
      final key = GlobalKey();
      final minScale = RadarViewport.minScaleForRange(460);
      final controller = TransformationController(
        _centreOn(minScale, (0.0, 0.0)),
      );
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
      T painter<T extends CustomPainter>() => tester
          .widgetList<CustomPaint>(find.byType(CustomPaint))
          .map((w) => w.painter)
          .whereType<T>()
          .single;

      final geometry = RadarGeometry.fromView(
        const Size(_side, _side),
        460,
        controller.value,
      );
      expect(
        geometry.pxPerKm,
        closeTo(_side / 6000, 1e-6),
        reason: '6000 km across',
      );

      // State lines (near white) far beyond the old 460 km circle, all around.
      final raw = await tester.runAsync(() async {
        final boundary =
            key.currentContext!.findRenderObject()! as RenderRepaintBoundary;
        final image = await boundary.toImage(pixelRatio: 1);
        try {
          return (await image.toByteData(
            format: ui.ImageByteFormat.rawStraightRgba,
          ))!;
        } finally {
          image.dispose();
        }
      });
      final quadrants = <String, int>{};
      for (var y = 0; y < _side; y++) {
        for (var x = 0; x < _side; x++) {
          final i = (y * _side.toInt() + x) * 4;
          final bright =
              raw!.getUint8(i) > 200 &&
              raw.getUint8(i + 1) > 200 &&
              raw.getUint8(i + 2) > 200;
          if (!bright) continue;
          final (kx, ky) = geometry.screenToKm(Offset(x + 0.5, y + 0.5));
          if (math.sqrt(kx * kx + ky * ky) < 1000) continue;
          final q = '${ky > 0 ? 'N' : 'S'}${kx > 0 ? 'E' : 'W'}';
          quadrants[q] = (quadrants[q] ?? 0) + 1;
        }
      }
      debugPrint('state-line pixels past 1000 km by quadrant: $quadrants');
      expect(
        quadrants['NW'] ?? 0,
        greaterThan(500),
        reason: 'Texas to the Great Lakes',
      );
      expect(
        quadrants['NE'] ?? 0,
        greaterThan(500),
        reason: 'the Carolinas to New England',
      );

      // Only states (and million-plus cities) at this scale.
      final overlays = painter<OverlayPainter>().overlays;
      final drawn = [
        for (final o in overlays)
          if (o.style.visibleAt(geometry.pxPerKm))
            o.style.asset.split('/').last,
      ];
      expect(drawn, ['states.shp']);

      // Paint cost of the map layers at this view, recorded off screen.
      final overlayPainter = painter<OverlayPainter>();
      final cityPainter = painter<CityPainter>();
      final times = <int>[];
      for (var i = 0; i < 40; i++) {
        final recorder = ui.PictureRecorder();
        final canvas = Canvas(recorder);
        final watch = Stopwatch()..start();
        overlayPainter.paint(canvas, const Size(_side, _side));
        cityPainter.paint(canvas, const Size(_side, _side));
        watch.stop();
        recorder.endRecording().dispose();
        times.add(watch.elapsedMicroseconds);
      }
      final first = times.first;
      final sorted = [...times]..sort();
      final median = sorted[sorted.length ~/ 2];
      debugPrint(
        'map paint at min zoom: first ${first / 1000} ms, median ${median / 1000} ms',
      );
      expect(median, lessThan(8000), reason: 'paint under 8 ms');
    },
  );
}

Future<void> _waitUntil(WidgetTester tester, bool Function() condition) async {
  for (var i = 0; i < 800; i++) {
    try {
      if (condition()) break;
    } on StateError {
      // A painter is momentarily absent.
    }
    await tester.runAsync(
      () => Future<void>.delayed(const Duration(milliseconds: 25)),
    );
    await tester.pump();
  }
  expect(condition(), isTrue, reason: 'condition never became true');
}

/// View that puts radar-relative [focusKm] at the canvas centre at [zoom].
Matrix4 _centreOn(double zoom, (double, double) focusKm) {
  final base = RadarGeometry.fromView(
    const Size(_side, _side),
    460,
    Matrix4.identity(),
  );
  final p = base.kmToScreen(focusKm.$1, focusKm.$2);
  return Matrix4.translationValues(
    _side / 2 - zoom * p.dx,
    _side / 2 - zoom * p.dy,
    0,
  )..multiply(Matrix4.diagonal3Values(zoom, zoom, zoom));
}

Future<void> _waitFor<T extends CustomPainter>(WidgetTester tester) async {
  final painted = find.byWidgetPredicate(
    (w) => w is CustomPaint && w.painter is T,
  );
  for (var i = 0; i < 800 && painted.evaluate().isEmpty; i++) {
    await tester.runAsync(
      () => Future<void>.delayed(const Duration(milliseconds: 25)),
    );
    await tester.pump();
  }
  expect(painted, findsOneWidget, reason: '$T never appeared');
  expect(find.byType(RadarView), findsOneWidget);
  await tester.pump();
}

Future<ByteData> _capture(WidgetTester tester, GlobalKey key) async {
  final boundary =
      key.currentContext!.findRenderObject()! as RenderRepaintBoundary;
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
