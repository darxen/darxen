import 'dart:io';
import 'dart:math' as math;
import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:darxen/src/rust/api/radar.dart';
import 'package:darxen/src/rust/frb_generated.dart';
import 'package:darxen/widgets/overlay_painter.dart';
import 'package:darxen/widgets/radar_geometry.dart';
import 'package:darxen/widgets/radar_view.dart';
import 'package:darxen/widgets/radar_viewport.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';

import 'map_waits.dart';

import '../test/segment_grids.dart';

const _p94Fixture = '../crates/darxen_core/tests/fixtures/p94r0-sample.sn';
const _cr37Sample = '../crates/darxen_core/tests/samples/cr-37-sample.sn';

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  setUpAll(() async => RustLib.init());

  // Mock frame (see mock_radar_frame in rust/src/api/radar.rs): 720 rows × 460
  // bins, level = 2 + bin·253/459, north/east 1° spokes = 0, bins 100–109 = the
  // 72.5 dBZ marker ring.
  // Canvas 400 × 400 → centre (200, 200), max range 200 px.
  testWidgets('shader maps azimuth, range and palette exactly', (tester) async {
    final key = GlobalKey();
    await _pumpRadar(tester, key, 'mock://', 400);
    final px = await _capture(tester, key, ui.ImageByteFormat.rawStraightRgba);

    List<int> at(int x, int y) {
      final i = (y * 400 + x) * 4;
      return px.buffer.asUint8List(i, 4).toList();
    }

    void expectColor(int x, int y, List<int> rgba, String why) {
      final actual = at(x, y);
      for (var c = 0; c < 4; c++) {
        expect(
          (actual[c] - rgba[c]).abs(),
          lessThanOrEqualTo(2),
          reason: '$why at ($x,$y): got $actual, want $rgba',
        );
      }
    }

    const transparent = [0, 0, 0, 0];
    expectColor(5, 5, transparent, 'outside max range');
    expectColor(201, 50, transparent, 'north spoke (0.57°) is level 0');
    expectColor(350, 201, transparent, 'east spoke (90.57°) is level 0');
    expectColor(200, 245, [
      0x98,
      0x54,
      0xC6,
      0xFF,
    ], 'south, bin 104 is the 72.5 dBZ marker ring');
    expectColor(139, 200, [0x04, 0xE9, 0xE7, 0xFF], 'west, bin 139 = 6 dBZ');
    expectColor(79, 200, [0xE5, 0xBC, 0x00, 0xFF], 'west, bin 277 = 44 dBZ');
    expectColor(9, 200, [0xFD, 0xFD, 0xFD, 0xFF], 'west, bin 438 = 88.5 dBZ');
  });

  // CR 124 nmi: 464 × 464 one-kilometre cells, 232 km each way. A 464 px
  // canvas is 1 px per km, so pixel (x, y) is cell (column x, row y).
  testWidgets('shader draws a whole-volume grid cell for cell', (tester) async {
    final path = File(_cr37Sample).absolute.path;
    final frame = await tester.runAsync(() => parseRadarFile(path: path));
    expect(
      (frame!.grid, frame.cols, frame.rows, frame.cellKm, frame.maxRangeKm),
      (true, 464, 464, 1.0, 232.0),
    );

    final key = GlobalKey();
    await _pumpRadar(tester, key, path, 464);
    final px = await _capture(tester, key, ui.ImageByteFormat.rawStraightRgba);
    var (checked, echoes, mismatched) = (0, 0, 0);
    for (var y = 0; y < 464; y += 2) {
      for (var x = 0; x < 464; x += 2) {
        final level = frame.radialBytes[(y * 464 + x) * 4];
        final p = frame.paletteRgba.sublist(level * 4, level * 4 + 4);
        final want = p[3] == 0 ? const [0, 0, 0, 0] : p;
        final got = px.buffer.asUint8List((y * 464 + x) * 4, 4);
        checked++;
        if (want[3] != 0) echoes++;
        if (List.generate(4, (c) => (got[c] - want[c]).abs()).any((d) => d > 2))
          mismatched++;
      }
    }
    expect(echoes, greaterThan(1000), reason: 'the sample has weather');
    expect(
      mismatched * 1000,
      lessThanOrEqualTo(checked),
      reason: '$mismatched of $checked pixels differ',
    );
  });

  // The wgpu renderer's smoothing tests (`crates/darxen_render/tests/
  // smooth_test.rs`), through `radar.frag`: a 2 × 2 grid of 100 km cells on
  // a 400 px canvas (2 px per km, the cells' centres at 100 and 300 px).
  testWidgets('smoothing blends a grid by value, halfway to 30 dBZ', (
    tester,
  ) async {
    final mock = await tester.runAsync(mockRadarFrame);
    final (ten, fifty) = (_dbz(10), _dbz(50));
    final frame = _synthetic(
      mock!,
      grid: (2, 2, 100),
      levels: [ten, fifty, ten, fifty],
    );
    final smooth = await _paintFrame(tester, frame, 400, smooth: true);
    List<int> code(int c) => frame.codePaletteRgba.sublist(c * 4, c * 4 + 4);
    List<int> level(int l) => frame.paletteRgba.sublist(l * 4, l * 4 + 4);
    _expectNear(_rgba(smooth, 400, 100, 100), level(ten), 'a 10 dBZ centre');
    _expectNear(_rgba(smooth, 400, 300, 300), level(fifty), 'a 50 dBZ centre');
    _expectNear(_rgba(smooth, 400, 200, 100), [
      0x00,
      0x8E,
      0x00,
      0xFF,
    ], '30 dBZ');
    // Every colour on the way is a code's, none a level's in between.
    final codes = [for (var c = 1; c < 256; c++) code(c)];
    for (var x = 100; x < 300; x += 4) {
      final got = _rgba(smooth, 400, x, 200);
      expect(
        codes.any(
          (c) => List.generate(
            4,
            (i) => (c[i] - got[i]).abs(),
          ).every((d) => d <= 2),
        ),
        isTrue,
        reason: 'x $x: $got',
      );
    }
    // Off, the halfway line is a hard edge.
    final crisp = await _paintFrame(tester, frame, 400, smooth: false);
    _expectNear(_rgba(crisp, 400, 198, 100), level(ten), 'crisp, west');
    _expectNear(_rgba(crisp, 400, 202, 100), level(fifty), 'crisp, east');
  });

  // 8 radials of 45°, 4 bins of 25 km: 10 dBZ from north round to south,
  // 50 dBZ the rest. North (between the last row and row 0) blends as south
  // does: no seam where the rows wrap.
  testWidgets('smoothing wraps around north without a seam', (tester) async {
    final mock = await tester.runAsync(mockRadarFrame);
    final (ten, fifty) = (_dbz(10), _dbz(50));
    final frame = _synthetic(
      mock!,
      polar: (8, 4, 25),
      levels: [
        for (var row = 0; row < 8; row++)
          for (var bin = 0; bin < 4; bin++) row < 4 ? ten : fifty,
      ],
    );
    final px = await _paintFrame(tester, frame, 400, smooth: true);
    // 60 km out at 2 px per km.
    List<int> at(double deg) {
      final r = deg * math.pi / 180;
      return _rgba(
        px,
        400,
        (200 + 120 * math.sin(r)).floor(),
        (200 - 120 * math.cos(r)).floor(),
      );
    }

    for (final d in [2.0, 8.0, 15.0, 20.0]) {
      _expectNear(at(d), at(180 - d), '$d° east of north');
      _expectNear(at(-d), at(180 + d), '$d° west of north');
    }
    final level = frame.paletteRgba;
    final blends = [for (var i = -40; i <= 40; i++) at(i * 0.5)]
        .where((c) => c[0] != level[ten * 4] || c[1] != level[ten * 4 + 1])
        .where((c) => c[0] != level[fifty * 4] || c[1] != level[fifty * 4 + 1]);
    expect(blends.length, greaterThan(20), reason: 'north blends');
  });

  testWidgets('renders the real KTBW P94 product', (tester) async {
    final file = File(_p94Fixture).absolute;
    expect(file.existsSync(), isTrue, reason: 'missing fixture ${file.path}');

    final key = GlobalKey();
    await _pumpRadar(tester, key, file.path, 500);
    final rgba = await _capture(
      tester,
      key,
      ui.ImageByteFormat.rawStraightRgba,
    );

    var painted = 0;
    for (var i = 3; i < rgba.lengthInBytes; i += 4) {
      if (rgba.getUint8(i) != 0) painted++;
    }
    expect(painted, greaterThan(1000), reason: 'expected visible echoes');

    final png = await _capture(tester, key, ui.ImageByteFormat.png);
    final out = File('build/radar_p94.png')..createSync(recursive: true);
    out.writeAsBytesSync(png.buffer.asUint8List());
    debugPrint('wrote ${out.absolute.path} ($painted painted px)');
  });

  // Canvas 400 × 400, max range 200 km → 1 px per km, radar at (200, 200).
  testWidgets(
    'overlay maps km to pixels, north up, and is not clipped to range',
    (tester) async {
      final key = GlobalKey();
      final overlay = overlayOf(
        const OverlayStyle(
          asset: 'unused',
          color: Color(0xFFFF0000),
          strokeWidth: 3,
        ),
        Float32List.fromList([
          0, 0, 0, 100, // 100 km due north → (200, 200)–(200, 100)
          150,
          150,
          190,
          150, // NE, entirely beyond 200 km: the map fills the view
        ]),
      );
      await tester.pumpWidget(
        Center(
          child: RepaintBoundary(
            key: key,
            child: SizedBox(
              width: 400,
              height: 400,
              child: CustomPaint(
                painter: OverlayPainter(overlays: [overlay], maxRangeKm: 200),
              ),
            ),
          ),
        ),
      );
      await tester.pump();
      final px = await _capture(
        tester,
        key,
        ui.ImageByteFormat.rawStraightRgba,
      );

      expect(_rgba(px, 400, 200, 150), [
        255,
        0,
        0,
        255,
      ], reason: 'on the north segment');
      expect(
        _rgba(px, 400, 200, 250)[3],
        0,
        reason: 'south of the radar: y must be flipped',
      );
      expect(
        _rgba(px, 400, 210, 150)[3],
        0,
        reason: '10 px east of a 3 px line',
      );
      expect(_rgba(px, 400, 370, 50), [
        255,
        0,
        0,
        255,
      ], reason: 'beyond max range: still drawn');
    },
  );

  testWidgets('renders KTBW P94 with state and county overlays', (
    tester,
  ) async {
    final file = File(_p94Fixture).absolute;
    final key = GlobalKey();
    await tester.pumpWidget(
      Center(
        child: RepaintBoundary(
          key: key,
          child: SizedBox(
            width: 600,
            height: 600,
            child: ColoredBox(
              color: const Color(0xFF101418),
              child: RadarView(
                file.path,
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
    await waitForMap(tester);

    final px = await _capture(tester, key, ui.ImageByteFormat.rawStraightRgba);
    var white = 0;
    for (var y = 0; y < 600; y++) {
      for (var x = 0; x < 600; x++) {
        final p = _rgba(px, 600, x, y);
        if (p[0] > 230 && p[1] > 230 && p[2] > 230) white++;
      }
    }
    expect(white, greaterThan(300), reason: 'state outlines should be visible');

    final png = await _capture(tester, key, ui.ImageByteFormat.png);
    final out = File('build/radar_p94_overlays.png')
      ..createSync(recursive: true);
    out.writeAsBytesSync(png.buffer.asUint8List());
    debugPrint('wrote ${out.absolute.path} ($white white px)');
  });

  // The worst cases for map paint: just above the rivers/highways/counties
  // cut-offs, with every visible layer at its coarsest exact level.
  group('map paint at wide zoom', () {
    const canvas = Size(1200, 900);
    late List<ProjectedOverlay> overlays;
    setUpAll(() async {
      overlays = [
        for (final style in standardMapOverlays)
          ProjectedOverlay.around(style, siteLat: 27.705, siteLon: -82.402),
      ];
    });

    for (final (pxPerKm, layers) in [(0.51, 4), (0.36, 2)]) {
      testWidgets('$pxPerKm px/km: $layers layers, < 30,000 segments, < 4 ms', (
        tester,
      ) async {
        // Centred on the radar; 460 km fills the shorter side at zoom 1.
        final base = canvas.shortestSide / 2 / 460;
        final zoom = pxPerKm / base;
        final view = Matrix4.translationValues(
          canvas.width / 2 * (1 - zoom),
          canvas.height / 2 * (1 - zoom),
          0,
        )..multiply(Matrix4.diagonal3Values(zoom, zoom, 1));
        final geometry = RadarGeometry.fromView(canvas, 460, view);
        expect(geometry.pxPerKm, closeTo(pxPerKm, 1e-9));

        final visible = [
          for (final o in overlays)
            if (o.style.visibleAt(pxPerKm)) o,
        ];
        expect(visible, hasLength(layers));
        await Future.wait([for (final o in visible) o.prepare(pxPerKm)]);
        var segments = 0;
        for (final o in visible) {
          final n = o.segmentsFor(geometry, canvas).length ~/ 4;
          debugPrint(
            '  ${o.style.asset.split('/').last}: level ${o.lastLevel}, $n segments',
          );
          segments += n;
        }

        final painter = OverlayPainter(
          overlays: overlays,
          maxRangeKm: 460,
          view: ValueNotifier(view),
        );
        final record = <int>[], raster = <int>[];
        for (var i = 0; i < 30; i++) {
          final recorder = ui.PictureRecorder();
          final watch = Stopwatch()..start();
          painter.paint(Canvas(recorder), canvas);
          final picture = recorder.endRecording();
          record.add(watch.elapsedMicroseconds);
          // Rasterise too: the stroke count is what the GPU pays for.
          final image = await tester.runAsync(
            () => picture.toImage(canvas.width.toInt(), canvas.height.toInt()),
          );
          raster.add(watch.elapsedMicroseconds);
          image!.dispose();
          picture.dispose();
        }
        // The same readback with nothing drawn: toImage's own overhead.
        final empty = <int>[];
        for (var i = 0; i < 10; i++) {
          final watch = Stopwatch()..start();
          final recorder = ui.PictureRecorder();
          Canvas(recorder);
          final picture = recorder.endRecording();
          final image = await tester.runAsync(
            () => picture.toImage(canvas.width.toInt(), canvas.height.toInt()),
          );
          empty.add(watch.elapsedMicroseconds);
          image!.dispose();
          picture.dispose();
        }
        int median(List<int> xs) => (xs.toList()..sort())[xs.length ~/ 2];
        debugPrint('empty picture → image median ${median(empty) / 1000} ms');
        debugPrint(
          '$pxPerKm px/km: $segments segments; paint (record) median ${median(record) / 1000} ms, '
          'record + rasterise median ${median(raster) / 1000} ms',
        );
        expect(segments, lessThan(30000));
        expect(median(record), lessThan(4000), reason: 'paint under 4 ms');
      });
    }
  });
}

/// N0B's level for [dbz]: `2 + 2 × (dBZ + 32)`.
int _dbz(double dbz) => (2 + 2 * (dbz + 32)).toInt();

/// [mock]'s scale and palettes over a synthetic [grid] (cols, rows,
/// cell km) or [polar] sweep (radials, bins, bin km) of [levels], with the
/// smoothing codes `darxen_core` would give (N0B: `1 + round(254 ×
/// (dBZ + 32) / 126.5)`).
RadarFrame _synthetic(
  RadarFrame mock, {
  (int, int, double)? grid,
  (int, int, double)? polar,
  required List<int> levels,
}) {
  final texels = Uint8List(levels.length * 4);
  for (final (i, l) in levels.indexed) {
    final value = l >= 2;
    final dbz = (l - 2) / 2 - 32;
    texels
      ..[i * 4] = l
      ..[i * 4 + 1] = value ? 1 + (254 * (dbz + 32) / 126.5).round() : 0
      ..[i * 4 + 2] = value ? 255 : 0
      ..[i * 4 + 3] = 255;
  }
  final (cols, rows, cellKm) = grid ?? (0, 0, 0.0);
  final (radials, bins, binKm) = polar ?? (0, 0, 0.0);
  return RadarFrame(
    siteId: mock.siteId,
    siteLat: mock.siteLat,
    siteLon: mock.siteLon,
    info: mock.info,
    grid: grid != null,
    textureWidth: grid != null ? cols : bins,
    textureHeight: grid != null ? rows : radials,
    numRadials: radials,
    numBins: bins,
    firstBinKm: 0,
    binSizeKm: binKm,
    cols: cols,
    rows: rows,
    cellKm: cellKm,
    maxRangeKm: grid != null ? cols * cellKm / 2 : bins * binKm,
    radialBytes: texels,
    paletteRgba: mock.paletteRgba,
    smoothable: true,
    codePaletteRgba: mock.codePaletteRgba,
  );
}

/// [frame] drawn on a [side] px square, straight RGBA.
Future<ByteData> _paintFrame(
  WidgetTester tester,
  RadarFrame frame,
  double side, {
  required bool smooth,
}) async {
  final sweep = await tester.runAsync(() => RadarSweepResource.create(frame));
  addTearDown(sweep!.dispose);
  final key = GlobalKey();
  await tester.pumpWidget(
    Center(
      child: RepaintBoundary(
        key: key,
        child: SizedBox.square(
          dimension: side,
          child: CustomPaint(painter: RadarPainter(sweep, smooth: smooth)),
        ),
      ),
    ),
  );
  return _capture(tester, key, ui.ImageByteFormat.rawStraightRgba);
}

void _expectNear(List<int> got, List<int> want, String why) {
  expect(
    List.generate(4, (c) => (got[c] - want[c]).abs()).every((d) => d <= 2),
    isTrue,
    reason: '$why: got $got, want $want',
  );
}

List<int> _rgba(ByteData data, int width, int x, int y) =>
    data.buffer.asUint8List((y * width + x) * 4, 4).toList();

Future<void> _pumpRadar(
  WidgetTester tester,
  GlobalKey key,
  String path,
  double side,
) async {
  await tester.pumpWidget(
    Center(
      child: RepaintBoundary(
        key: key,
        child: SizedBox(width: side, height: side, child: RadarView(path)),
      ),
    ),
  );
  await _waitForRadar(tester);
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
  GlobalKey key,
  ui.ImageByteFormat format,
) async {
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
