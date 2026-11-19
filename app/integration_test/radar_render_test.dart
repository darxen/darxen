import 'dart:io';
import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:darxen/src/rust/frb_generated.dart';
import 'package:darxen/widgets/overlay_painter.dart';
import 'package:darxen/widgets/radar_view.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';

const _p94Fixture = '../crates/darxen_core/tests/fixtures/p94r0-sample.sn';

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  setUpAll(() async => RustLib.init());

  // Mock frame (see mock_radar_frame in rust/src/api/radar.rs): 720 rows × 460
  // bins, level = 2 + bin·253/459, north/east 1° spokes = 0, bins 100–109 = 1.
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
        expect((actual[c] - rgba[c]).abs(), lessThanOrEqualTo(2),
            reason: '$why at ($x,$y): got $actual, want $rgba');
      }
    }

    const transparent = [0, 0, 0, 0];
    expectColor(5, 5, transparent, 'outside max range');
    expectColor(201, 50, transparent, 'north spoke (0.57°) is level 0');
    expectColor(350, 201, transparent, 'east spoke (90.57°) is level 0');
    expectColor(200, 245, [0x98, 0x54, 0xC6, 0xFF], 'south, bin 104 is the 72.5 dBZ marker ring');
    expectColor(139, 200, [0x04, 0xE9, 0xE7, 0xFF], 'west, bin 139 = 6 dBZ');
    expectColor(79, 200, [0xE5, 0xBC, 0x00, 0xFF], 'west, bin 277 = 44 dBZ');
    expectColor(9, 200, [0xFD, 0xFD, 0xFD, 0xFF], 'west, bin 438 = 88.5 dBZ');
  });

  testWidgets('renders the real KTBW P94 product', (tester) async {
    final file = File(_p94Fixture).absolute;
    expect(file.existsSync(), isTrue, reason: 'missing fixture ${file.path}');

    final key = GlobalKey();
    await _pumpRadar(tester, key, file.path, 500);
    final rgba = await _capture(tester, key, ui.ImageByteFormat.rawStraightRgba);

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
  testWidgets('overlay maps km to pixels, north up, and is not clipped to range', (tester) async {
    final key = GlobalKey();
    final overlay = ProjectedOverlay(
      const OverlayStyle(asset: 'unused', color: Color(0xFFFF0000), strokeWidth: 3),
      Float32List.fromList([
        0, 0, 0, 100, // 100 km due north → (200, 200)–(200, 100)
        150, 150, 190, 150, // NE, entirely beyond 200 km: the map fills the view
      ]),
    );
    await tester.pumpWidget(
      Center(
        child: RepaintBoundary(
          key: key,
          child: SizedBox(
            width: 400,
            height: 400,
            child: CustomPaint(painter: OverlayPainter(overlays: [overlay], maxRangeKm: 200)),
          ),
        ),
      ),
    );
    await tester.pump();
    final px = await _capture(tester, key, ui.ImageByteFormat.rawStraightRgba);

    expect(_rgba(px, 400, 200, 150), [255, 0, 0, 255], reason: 'on the north segment');
    expect(_rgba(px, 400, 200, 250)[3], 0, reason: 'south of the radar: y must be flipped');
    expect(_rgba(px, 400, 210, 150)[3], 0, reason: '10 px east of a 3 px line');
    expect(_rgba(px, 400, 370, 50), [255, 0, 0, 255], reason: 'beyond max range: still drawn');
  });

  testWidgets('renders KTBW P94 with state and county overlays', (tester) async {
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
    final out = File('build/radar_p94_overlays.png')..createSync(recursive: true);
    out.writeAsBytesSync(png.buffer.asUint8List());
    debugPrint('wrote ${out.absolute.path} ($white white px)');
  });
}

List<int> _rgba(ByteData data, int width, int x, int y) =>
    data.buffer.asUint8List((y * width + x) * 4, 4).toList();

Future<void> _pumpRadar(WidgetTester tester, GlobalKey key, String path, double side) async {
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
    await tester.runAsync(() => Future<void>.delayed(const Duration(milliseconds: 25)));
    await tester.pump();
  }
  expect(painted, findsOneWidget, reason: 'radar layer never loaded');
  await tester.pump();
}

Future<ByteData> _capture(WidgetTester tester, GlobalKey key, ui.ImageByteFormat format) async {
  final boundary = key.currentContext!.findRenderObject()! as RenderRepaintBoundary;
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
