import 'dart:io';
import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:darxen/src/rust/frb_generated.dart';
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
    expectColor(200, 245, [0x77, 0x00, 0x7D, 0xFF], 'south, bin 104 is range-folded');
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
}

Future<void> _pumpRadar(WidgetTester tester, GlobalKey key, String path, double side) async {
  await tester.pumpWidget(
    Center(
      child: RepaintBoundary(
        key: key,
        child: SizedBox(width: side, height: side, child: RadarView(path)),
      ),
    ),
  );
  final painted = find.byWidgetPredicate(
    (w) => w is CustomPaint && w.painter is RadarPainter,
  );
  for (var i = 0; i < 200 && painted.evaluate().isEmpty; i++) {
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
