import 'dart:async';
import 'dart:io';
import 'dart:ui' as ui;

import 'package:darxen/src/rust/api/annotation.dart';
import 'package:darxen/src/rust/api/live.dart';
import 'package:darxen/src/rust/frb_generated.dart';
import 'package:darxen/src/rust/api/volume.dart';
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
  Future<VolumeGridDto> build(Uint8List bytes) => buildVolumeGrid(bytes: bytes);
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

    // The switch: back to the echo tops (none here: no watch).
    await tester.tap(find.byKey(const Key('storm3dMode.echoTops')));
    await tester.pump();
    expect(layer.mode, Storm3DMode.echoTops);
    expect(layer.volume, isNull);
  });
}
