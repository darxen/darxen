import 'dart:async';
import 'dart:io';
import 'dart:math' as math;
import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:darxen/src/rust/api/annotation.dart';
import 'package:darxen/src/rust/api/live.dart';
import 'package:darxen/src/rust/api/volume.dart';
import 'package:darxen/src/rust/frb_generated.dart';
import 'package:darxen/src/storm3d_feed.dart';
import 'package:darxen/src/storm3d_volume.dart';
import 'package:darxen/widgets/live_radar.dart';
import 'package:darxen/widgets/radar_info_overlay.dart';
import 'package:darxen/widgets/radar_viewport.dart';
import 'package:darxen/widgets/storm3d_view.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:material_ui/material_ui.dart';

/// KRTX, the 2026-12-19 06:24:42Z volume: showers east of Portland.
const _samples = '../crates/darxen_core/tests/samples';
const _volume = 1797661482;
const _side = 700.0;

/// Where to write the views as PNGs (`--dart-define=STORM3D_SHOTS=dir`);
/// empty writes none.
const _shots = String.fromEnvironment('STORM3D_SHOTS');

/// An echo tops watch holding the fixture, as a live watch's window would.
LiveRadarController _watch(String uri, int frameCount) {
  final updates = StreamController<LiveUpdate>();
  updates.add(
    LiveUpdate(
      site: 'KRTX',
      product: 'EET',
      frames: [
        LiveFrameInfo(
          path: File('$_samples/eet-135-sample.sn').absolute.path,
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

Future<void> _settle(WidgetTester tester, bool Function() done) async {
  for (var i = 0; i < 400 && !done(); i++) {
    await tester.runAsync(
      () => Future<void>.delayed(const Duration(milliseconds: 25)),
    );
    await tester.pump();
  }
}

Future<void> _shoot(WidgetTester tester, String name) async {
  if (_shots.isEmpty) return;
  final boundary = tester.renderObject(
    find.byKey(const Key('shot')),
  ) as RenderRepaintBoundary;
  await tester.runAsync(() async {
    final image = await boundary.toImage();
    final png = await image.toByteData(format: ui.ImageByteFormat.png);
    image.dispose();
    File('$_shots/$name.png').writeAsBytesSync(png!.buffer.asUint8List());
  });
}

/// The view's pixels now, RGBA, [_side] square.
Future<ByteData> _pixels(WidgetTester tester) async {
  final boundary = tester.renderObject(
    find.byKey(const Key('shot')),
  ) as RenderRepaintBoundary;
  return (await tester.runAsync(() async {
    final image = await boundary.toImage();
    final bytes = await image.toByteData();
    image.dispose();
    return bytes!;
  }))!;
}

/// The radar view of [path], [_side] square, with [layer] above it.
Future<void> _pumpViewport(
  WidgetTester tester,
  Storm3DLayer layer,
  TransformationController controller,
  String path,
) async {
  await tester.pumpWidget(
    MaterialApp(
      home: Storm3DScope(
        layer: layer,
        child: RadarInfoShortcuts(
          config: ValueNotifier(defaultAnnotationConfig()),
          child: Center(
            child: RepaintBoundary(
              key: const Key('shot'),
              child: SizedBox(
                width: _side,
                height: _side,
                child: ColoredBox(
                  color: const Color(0xFF101418),
                  child: RadarViewport(
                    key: const Key('viewport'),
                    filePath: File(path).absolute.path,
                    controller: controller,
                    sites: null,
                  ),
                ),
              ),
            ),
          ),
        ),
      ),
    ),
  );
}

/// Hurricane Ian at Tampa: KTBW's Level II volume of 2022-09-28 19:01:42Z
/// and the same volume's Level III.
const _ian = '$_samples/ian-ktbw-2022-09-28';
const _ianVolume = 1664391702;

/// The bucket holding just Ian's volume; decoded by the real bridge.
class _IanBucket implements Level2Api {
  @override
  List<String> listUrls(String site, DateTime now, String? after) => ['list'];

  @override
  Level2Key? newest(String xml, String site, DateTime now) =>
      (key: 'ian', url: 'volume', scanEpoch: _ianVolume);

  @override
  Future<Uint8List> get(String url) async => url == 'list'
      ? Uint8List(0)
      : File('$_ian/KTBW20220928_190142_V06').readAsBytesSync();

  @override
  Future<Level2Build> build(Uint8List bytes) => BucketLevel2Api().build(bytes);
}

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  setUpAll(() async => RustLib.init());

  testWidgets('D shows the echo tops in 3D over the 2D view, and back', (
    tester,
  ) async {
    final layer = Storm3DLayer(open: _watch, mode: Storm3DMode.echoTops)
      ..follow(site: 'KRTX');
    addTearDown(layer.dispose);
    final controller = TransformationController();
    addTearDown(controller.dispose);
    await _pumpViewport(
      tester,
      layer,
      controller,
      '$_samples/br-94-eet-dvl-volume.sn',
    );
    final viewport = find.byKey(const Key('viewport'));
    await _settle(
      tester,
      () => tester.state<RadarViewportState>(viewport).mounted,
    );
    // Zoomed in on the showers: the 3D view starts at what this shows.
    await _settle(tester, () => false);
    tester.state<RadarViewportState>(viewport).showKm(3, 30, -10);
    await tester.pump();
    final view2D = controller.value.clone();
    await _shoot(tester, '2d');

    await tester.sendKeyEvent(LogicalKeyboardKey.keyD);
    await tester.pump();
    expect(layer.visible, isTrue);
    expect(find.byType(Storm3DView), findsOneWidget);
    expect(
      controller.value,
      Matrix4.identity(),
      reason: 'the 2D view shows the whole radar: the ground',
    );
    await _settle(
      tester,
      () =>
          layer.heightsFor(_volume) != null &&
          tester.widget<Storm3DView>(find.byType(Storm3DView)).ground != null,
    );
    final view = tester.widget<Storm3DView>(find.byType(Storm3DView));
    expect(view.heights, isNotNull);
    expect(view.heights!.frame.info.productCode, 135);
    expect(view.ground, isNotNull);
    expect(view.initialCamera.targetKm.$1, closeTo(30, 1));
    expect(view.initialCamera.targetKm.$2, closeTo(-10, 1));
    await _shoot(tester, '3d-start');

    // Gestures move the camera, not the 2D view.
    await tester.drag(find.byType(Storm3DView), const Offset(-40, 0));
    await tester.drag(
      find.byType(Storm3DView),
      const Offset(-150, 60),
      kind: PointerDeviceKind.mouse,
      buttons: kSecondaryMouseButton,
    );
    await tester.pump();
    expect(controller.value, Matrix4.identity());
    final camera = tester
        .state<Storm3DViewState>(find.byType(Storm3DView))
        .camera;
    expect(camera.yawDeg, isNot(0));
    await _shoot(tester, '3d-orbit');

    await tester.sendKeyEvent(LogicalKeyboardKey.keyD);
    await tester.pump();
    expect(find.byType(Storm3DView), findsNothing);
    expect(controller.value, view2D, reason: 'back to the 2D view');
    await tester.pump();
    await _shoot(tester, '2d-after');
    expect(layer.heightsFor(_volume), isNull);
  });

  testWidgets('a surface on the GPU: a sphere of the right radius', (
    tester,
  ) async {
    // A 120 km grid: 53 dBZ at (0, 0, 10 km), 1 dBZ less a km out, so its
    // 45 dBZ surface is a sphere 8 km across, inside the grid.
    const side = 120, levels = 40, cols = 5, rows = 3;
    final atlas = Uint8List(cols * side * rows * side * 4);
    for (var i = 3; i < atlas.length; i += 4) {
      atlas[i] = 255;
    }
    for (var level = 0; level < levels; level++) {
      final (slice, channel) = (level ~/ 3, level % 3);
      final (tx, ty) = (slice % cols, slice ~/ cols);
      final z = (level + 0.5) * 0.5;
      for (var row = 0; row < side; row++) {
        final y = side / 2 - (row + 0.5);
        for (var col = 0; col < side; col++) {
          final x = col + 0.5 - side / 2;
          final r = math.sqrt(x * x + y * y + (z - 10) * (z - 10));
          final dbz = 53 - r;
          final code = dbz < 20 ? 0 : (dbz * 2 + 66).round();
          final px = (ty * side + row) * cols * side + tx * side + col;
          atlas[px * 4 + channel] = code;
        }
      }
    }
    final palette = Uint8List(256 * 2 * 4);
    for (var code = 0; code < 256; code++) {
      palette.setAll(code * 4, [255, 200, 0, 255]);
      palette.setAll((256 + code) * 4, [255, 255, 255, 255]);
    }
    final volume = await tester.runAsync(
      () => Storm3DVolume.create((
        grid: VolumeGridDto(
          site: 'TEST',
          scanEpoch: 0,
          side: side,
          levels: levels,
          cellKm: 1,
          levelKm: 0.5,
          atlasCols: cols,
          atlasRows: rows,
          atlasWidth: cols * side,
          atlasHeight: rows * side,
          atlasRgba: atlas,
          paletteRgba: palette,
          tiltsDeg: Float32List.fromList([0.5]),
          echoLevels: levels,
          maxDbz: 53,
        ),
        section: null,
        release: null,
      )),
    );
    addTearDown(volume!.dispose);

    const camera = Storm3DCamera(
      targetKm: (0, 0),
      pitchDeg: 89,
      distanceKm: 100,
    );
    const background = Color(0xFF101318);
    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: Center(
          child: RepaintBoundary(
            key: const Key('shot'),
            child: SizedBox.square(
              dimension: 600,
              child: Storm3DView(
                initialCamera: camera,
                heights: null,
                ground: null,
                mode: Storm3DMode.surfaces,
                volume: volume,
                volumeStatus: Storm3DVolumeStatus.ready,
                surfaces: const [45],
                background: background,
              ),
            ),
          ),
        ),
      ),
    );
    await _settle(
      tester,
      () =>
          tester
              .widget<CustomPaint>(find.byKey(const Key('storm3dCanvas')))
              .painter !=
          null,
    );
    await tester.pump();
    await _shoot(tester, 'sphere');

    final boundary = tester.renderObject(
      find.byKey(const Key('shot')),
    ) as RenderRepaintBoundary;
    final pixels = (await tester.runAsync(() async {
      final image = await boundary.toImage();
      final bytes = await image.toByteData();
      image.dispose();
      return bytes!;
    }))!;
    bool lit(int x, int y) {
      final i = (y * 600 + x) * 4;
      final b = background;
      return (pixels.getUint8(i) - (b.r * 255).round()).abs() > 24 ||
          (pixels.getUint8(i + 1) - (b.g * 255).round()).abs() > 24;
    }

    // Its outline: drawn heights are 3 times true, so the sphere is drawn
    // as an ellipsoid, 8 km out and 24 up and down from (0, 0, 30); its
    // outline the farthest any of it projects from the middle.
    const size = Size(600, 600);
    final middle = camera.project((0, 0, 30), size)!;
    final (cx, cy) = (middle.dx.round(), middle.dy.round());
    double reach(double ex, double ey, double Function(Offset) along) {
      var most = 0.0;
      for (var dz = -24.0; dz <= 24; dz += 0.1) {
        final r = 8 * math.sqrt(math.max(0, 1 - dz * dz / 576));
        final at = camera.project((ex * r, ey * r, 30 + dz), size)!;
        most = math.max(most, along(at - Offset(cx + 0.5, cy + 0.5)));
      }
      return most;
    }

    var left = cx, right = cx, top = cy, bottom = cy;
    while (left > 0 && lit(left - 1, cy)) {
      left--;
    }
    while (right < 599 && lit(right + 1, cy)) {
      right++;
    }
    while (top > 0 && lit(cx, top - 1)) {
      top--;
    }
    while (bottom < 599 && lit(cx, bottom + 1)) {
      bottom++;
    }
    final expected = (
      right: reach(1, 0, (o) => o.dx),
      left: reach(-1, 0, (o) => -o.dx),
      top: reach(0, 1, (o) => -o.dy),
      bottom: reach(0, -1, (o) => o.dy),
    );
    final measured = (
      right: right + 1 - (cx + 0.5),
      left: cx + 0.5 - left,
      top: cy + 0.5 - top,
      bottom: bottom + 1 - (cy + 0.5),
    );
    debugPrint('sphere: expected $expected px, measured $measured');
    expect(lit(cx, cy), isTrue, reason: 'closed: lit in the middle');
    expect(measured.right, closeTo(expected.right, 3));
    expect(measured.left, closeTo(expected.left, 3));
    expect(measured.top, closeTo(expected.top, 3));
    expect(measured.bottom, closeTo(expected.bottom, 3));
    // Lit all the way across: no holes.
    for (var x = left; x <= right; x++) {
      expect(lit(x, cy), isTrue, reason: 'a hole at $x');
    }
    final expectedR = expected.right;
    // Nothing outside it.
    expect(lit(cx + (expectedR * 1.2).round(), cy), isFalse);
    expect(lit(cx, cy - (expectedR * 1.2).round()), isFalse);
  });

  testWidgets('no seams: zoomed out, at diagonal headings', (tester) async {
    // Rays that missed the grid's box once drew NaN (black) through the
    // haze: up to 2,300 pixels a frame from 1,200 km at 25°–65°.
    final bytes = File('$_ian/KTBW20220928_190142_V06').readAsBytesSync();
    final volume = await tester.runAsync(
      () async => Storm3DVolume.create(await BucketLevel2Api().build(bytes)),
    );
    addTearDown(volume!.dispose);
    for (final mode in [Storm3DMode.reflectivity, Storm3DMode.surfaces]) {
      for (final yaw in [30.0, 45.0, 135.0, 205.0, 295.0]) {
        await tester.pumpWidget(
          Directionality(
            textDirection: TextDirection.ltr,
            child: Center(
              child: RepaintBoundary(
                key: const Key('shot'),
                child: SizedBox.square(
                  dimension: _side,
                  child: Storm3DView(
                    key: ValueKey('$mode$yaw'),
                    initialCamera: Storm3DCamera(
                      targetKm: (30, -20),
                      yawDeg: yaw,
                      pitchDeg: 55,
                      distanceKm: 1200,
                    ),
                    heights: null,
                    ground: null,
                    mode: mode,
                    volume: volume,
                    volumeStatus: Storm3DVolumeStatus.ready,
                  ),
                ),
              ),
            ),
          ),
        );
        await _settle(
          tester,
          () =>
              tester
                  .widget<CustomPaint>(find.byKey(const Key('storm3dCanvas')))
                  .painter !=
              null,
        );
        await tester.pump();
        final px = await _pixels(tester);
        var black = 0;
        for (var i = 0; i < px.lengthInBytes; i += 4) {
          if (px.getUint8(i) + px.getUint8(i + 1) + px.getUint8(i + 2) < 6) {
            black++;
          }
        }
        expect(black, 0, reason: '${mode.name} at $yaw°');
      }
    }
  });

  testWidgets('a supercell: Greenfield, Iowa', (tester) async {
    final bytes = File(
      '$_samples/greenfield-kdmx-2024-05-21/KDMX20240521_203757_V06',
    ).readAsBytesSync();
    final volume = await tester.runAsync(
      () async => Storm3DVolume.create(await BucketLevel2Api().build(bytes)),
    );
    addTearDown(volume!.dispose);
    expect(volume.grid.maxDbz, greaterThanOrEqualTo(65));

    // The storm, 97 km south-west of the radar, from the south-east.
    const camera = Storm3DCamera(
      targetKm: (-55, -80),
      yawDeg: 315,
      pitchDeg: 22,
      distanceKm: 90,
    );
    var mode = Storm3DMode.surfaces;
    var surfaces = const [30, 45, 60];
    var height = 3.0;
    late StateSetter rebuild;
    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: Center(
          child: RepaintBoundary(
            key: const Key('shot'),
            child: SizedBox.square(
              dimension: _side,
              child: StatefulBuilder(
                builder: (context, setState) {
                  rebuild = setState;
                  return Storm3DView(
                    initialCamera: camera,
                    heights: null,
                    ground: null,
                    mode: mode,
                    volume: volume,
                    volumeStatus: Storm3DVolumeStatus.ready,
                    onMode: (m) => setState(() => mode = m),
                    surfaces: surfaces,
                    onSurface: (_) {},
                    exaggeration: height,
                    onExaggeration: (h) => setState(() => height = h),
                  );
                },
              ),
            ),
          ),
        ),
      ),
    );
    await _settle(
      tester,
      () =>
          tester
              .widget<CustomPaint>(find.byKey(const Key('storm3dCanvas')))
              .painter !=
          null,
    );
    await tester.pump();
    await _shoot(tester, 'greenfield-surfaces');
    rebuild(() => surfaces = const [45, 60]);
    await tester.pump();
    await _shoot(tester, 'greenfield-surfaces-45');
    rebuild(() => height = 1);
    await tester.pump();
    expect(find.text('Height ×1'), findsOneWidget);
    await _shoot(tester, 'greenfield-true-scale');
    rebuild(() => height = 8);
    await tester.pump();
    await _shoot(tester, 'greenfield-x8');
    rebuild(() => height = 3);
    await tester.pump();
    rebuild(() => mode = Storm3DMode.reflectivity);
    await tester.pump();
    await _shoot(tester, 'greenfield-cloud');

    // A cut south-west to north-east through the core.
    final canvas = find.byType(Storm3DView);
    final state = tester.state<Storm3DViewState>(canvas);
    final size = tester.getSize(canvas);
    final topLeft = tester.getTopLeft(canvas);
    await tester.tap(find.byKey(const Key('storm3dSection')));
    await tester.pump();
    for (final end in const [(-70.0, -95.0), (-40.0, -65.0)]) {
      await tester.tapAt(
        topLeft + state.camera.project((end.$1, end.$2, 0), size)!,
      );
      await tester.pump();
    }
    final title = find.textContaining('Cross-section A to B');
    expect(title, findsOneWidget);
    final max = int.parse(
      RegExp(r'max (\d+) dBZ')
          .firstMatch(tester.widget<Text>(title).data!)!
          .group(1)!,
    );
    expect(max, greaterThanOrEqualTo(65), reason: 'through the core');
    await _settle(
      tester,
      () =>
          (tester
                      .widget<CustomPaint>(
                        find.descendant(
                          of: find.byKey(const Key('storm3dSectionPanel')),
                          matching: find.byType(CustomPaint),
                        ),
                      )
                      .painter!
                  as CrossSectionPainter)
              .image !=
          null,
    );
    await _shoot(tester, 'greenfield-section');

    // Dragging B north-east along the storm: the panel follows the drag.
    String panelTitle() => tester.widget<Text>(title).data!;
    final before = panelTitle();
    final (bx, by) = state.section!.$2;
    final drag = await tester.startGesture(
      topLeft + state.camera.project((bx, by, 0), size)!,
    );
    final titles = <String>{};
    for (var i = 0; i < 8; i++) {
      await drag.moveBy(const Offset(10, -4));
      await tester.pump();
      titles.add(panelTitle());
    }
    await drag.up();
    await tester.pump(const Duration(milliseconds: 400));
    expect(titles.length, greaterThan(2), reason: 'updated while dragging');
    expect(panelTitle(), isNot(before));
    final (ax, ay) = state.section!.$1;
    expect(ax, closeTo(-70, 0.01), reason: 'A stayed');
    expect(ay, closeTo(-95, 0.01), reason: 'A stayed');
    await _settle(tester, () => false);
    await _shoot(tester, 'greenfield-section-dragged');
  });

  testWidgets('the reflectivity volume: Ian making landfall', (tester) async {
    final layer = Storm3DLayer(
      open: _watch,
      level2: _IanBucket(),
      mode: Storm3DMode.reflectivity,
    )..follow(site: 'KTBW');
    addTearDown(layer.dispose);
    final controller = TransformationController();
    addTearDown(controller.dispose);
    await _pumpViewport(
      tester,
      layer,
      controller,
      '$_ian/TBW_N0B_2022_09_28_19_01_42',
    );
    final viewport = find.byKey(const Key('viewport'));
    await _settle(tester, () => false);
    // The eyewall coming ashore, south of the radar.
    tester.state<RadarViewportState>(viewport).showKm(2, 10, -90);
    await tester.pump();
    await _shoot(tester, 'ian-2d');

    await tester.sendKeyEvent(LogicalKeyboardKey.keyD);
    await tester.pump();
    final started = DateTime.now();
    await _settle(
      tester,
      () =>
          layer.volume != null &&
          tester.widget<Storm3DView>(find.byType(Storm3DView)).ground != null,
    );
    final view = tester.widget<Storm3DView>(find.byType(Storm3DView));
    expect(view.mode, Storm3DMode.reflectivity);
    expect(view.volume?.scanEpoch, _ianVolume);
    expect(view.volume?.grid.tiltsDeg.length, 14);
    expect(
      tester
          .widget<CustomPaint>(find.byKey(const Key('storm3dCanvas')))
          .painter,
      isA<Storm3DVolumePainter>(),
    );
    expect(find.text('Volume scan 19:01Z'), findsOneWidget);
    debugPrint('3D volume loaded in ${DateTime.now().difference(started)}');
    await _shoot(tester, 'ian-3d');

    // Lower and from the south-west, looking into the eyewall.
    await tester.drag(
      find.byType(Storm3DView),
      const Offset(-120, -120),
      kind: PointerDeviceKind.mouse,
      buttons: kSecondaryMouseButton,
    );
    await tester.pump();
    await _shoot(tester, 'ian-3d-low');

    // Surfaces, from there and from the start (a double tap).
    await tester.tap(find.byKey(const Key('storm3dMode.surfaces')));
    await tester.pump();
    expect(layer.mode, Storm3DMode.surfaces);
    expect(
      (tester
                  .widget<CustomPaint>(find.byKey(const Key('storm3dCanvas')))
                  .painter!
              as Storm3DVolumePainter)
          .surfaces,
      [30, 45, 60],
    );
    await _shoot(tester, 'ian-surfaces-low');
    final canvas = find.byType(Storm3DView);
    await tester.tap(canvas);
    await tester.pump(const Duration(milliseconds: 50));
    await tester.tap(canvas);
    await tester.pump(const Duration(milliseconds: 400));
    await _shoot(tester, 'ian-surfaces');
    // The outer surface off: the cores inside.
    await tester.tap(find.byKey(const Key('storm3dSurface.30')));
    await tester.pump();
    expect(layer.surfaces, [45, 60]);
    await _shoot(tester, 'ian-surfaces-45');
    await tester.tap(find.byKey(const Key('storm3dSurface.30')));
    await tester.pump();

    // A cross-section north to south through the eyewall.
    final state = tester.state<Storm3DViewState>(canvas);
    final size = tester.getSize(canvas);
    final topLeft = tester.getTopLeft(canvas);
    await tester.tap(find.byKey(const Key('storm3dSection')));
    await tester.pump();
    final before = await _pixels(tester);
    final ends = [
      for (final end in const [(10.0, -50.0), (10.0, -130.0)])
        state.camera.project((end.$1, end.$2, 0), size)!,
    ];
    await tester.tapAt(topLeft + ends[0]);
    await tester.pump();
    // With A alone, only the mark near A changes: no curtain yet (once a
    // plane out to the horizon), no seam where it's seen edge-on.
    final withA = await _pixels(tester);
    final a =
        topLeft - tester.getTopLeft(find.byKey(const Key('shot'))) + ends[0];
    var changed = 0;
    for (var y = 130; y < _side - 40; y++) {
      for (var x = 0; x < _side; x++) {
        if ((Offset(x + 0.5, y + 0.5) - a).distance < 40) continue;
        final i = (y * _side.toInt() + x) * 4;
        for (var c = 0; c < 3; c++) {
          if ((before.getUint8(i + c) - withA.getUint8(i + c)).abs() > 8) {
            changed++;
            break;
          }
        }
      }
    }
    expect(changed, 0, reason: 'pixels changed away from A');
    await _shoot(tester, 'ian-section-a');
    await tester.tapAt(topLeft + ends[1]);
    await tester.pump();
    final ((ax, ay), (bx, by)) = state.section!;
    expect(ax, closeTo(10, 0.5));
    expect(ay, closeTo(-50, 0.5));
    expect(bx, closeTo(10, 0.5));
    expect(by, closeTo(-130, 0.5));
    await _settle(
      tester,
      () =>
          (tester
                      .widget<CustomPaint>(
                        find.descendant(
                          of: find.byKey(const Key('storm3dSectionPanel')),
                          matching: find.byType(CustomPaint),
                        ),
                      )
                      .painter!
                  as CrossSectionPainter)
              .image !=
          null,
    );
    final title = find.textContaining('Cross-section A to B, 80 km, max ');
    expect(title, findsOneWidget);
    final max = int.parse(
      RegExp(r'max (\d+) dBZ')
          .firstMatch(tester.widget<Text>(title).data!)!
          .group(1)!,
    );
    expect(max, inInclusiveRange(45, 60), reason: 'the eyewall');
    await _shoot(tester, 'ian-section');

    // The switch: back to the echo tops (none here: no watch).
    await tester.tap(find.byKey(const Key('storm3dMode.echoTops')));
    await tester.pump();
    expect(layer.mode, Storm3DMode.echoTops);
    expect(layer.volume, isNull);
  });
}
