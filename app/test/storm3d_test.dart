import 'dart:convert';
import 'dart:math' as math;
import 'dart:typed_data';

import 'package:darxen/src/app_prefs.dart';
import 'package:darxen/src/rust/api/volume.dart';
import 'package:darxen/src/storm3d_feed.dart';
import 'package:darxen/src/storm3d_volume.dart';
import 'package:darxen/widgets/radar_info_overlay.dart';
import 'package:darxen/widgets/product_toolbar.dart';
import 'package:darxen/widgets/radar_view.dart';
import 'package:darxen/widgets/storm3d_button.dart';
import 'package:darxen/widgets/storm3d_view.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'live_radar_controller_test.dart' show testAnnotationConfig;
import 'radar_info_overlay_test.dart' show mockFrame;
import 'storm_layer_test.dart' show FakeWatches;

void expectNear(
  (double, double, double) actual,
  (double, double, double) expected,
) {
  expect(actual.$1, closeTo(expected.$1, 1e-6), reason: '$actual');
  expect(actual.$2, closeTo(expected.$2, 1e-6), reason: '$actual');
  expect(actual.$3, closeTo(expected.$3, 1e-6), reason: '$actual');
}

/// The bucket as lists of `key@epoch` per day: `today` (each listing after
/// the key it's given) and `yesterday`; a volume's bytes are its epoch.
class FakeLevel2 implements Level2Api {
  final days = <String, List<(String, int)>>{'today': [], 'yesterday': []};
  final requests = <String>[];
  final built = <int>[];
  bool failVolumes = false;

  @override
  List<String> listUrls(String site, DateTime now, String? after) => [
    'list:today:$site:${after ?? ''}',
    'list:yesterday:$site:',
  ];

  @override
  Level2Key? newest(String xml, String site, DateTime now) {
    if (xml.isEmpty) return null;
    final (key, epoch) = xml.split(',').map((e) {
      final [k, t] = e.split('@');
      return (k, int.parse(t));
    }).last;
    return (key: key, url: 'get:$key', scanEpoch: epoch);
  }

  @override
  Future<Uint8List> get(String url) async {
    requests.add(url);
    if (url.startsWith('list:')) {
      final [_, day, _, after] = url.split(':');
      final keys = days[day]!.where((k) => k.$1.compareTo(after) > 0);
      return utf8.encode(keys.map((k) => '${k.$1}@${k.$2}').join(','));
    }
    if (failVolumes) throw StateError('HTTP 503');
    final key = url.substring(4);
    final epoch = [
      ...days['today']!,
      ...days['yesterday']!,
    ].firstWhere((k) => k.$1 == key).$2;
    return utf8.encode('$epoch');
  }

  /// The volumes whose grids were released, by scan time.
  final released = <int>[];

  /// The cuts asked for, (ax, ay, bx, by).
  final sections = <(double, double, double, double)>[];

  @override
  Future<Level2Build> build(Uint8List bytes) async {
    final epoch = int.parse(utf8.decode(bytes));
    built.add(epoch);
    final grid = VolumeGridDto(
      site: 'KTBW',
      scanEpoch: epoch,
      side: 2,
      levels: 3,
      cellKm: 1,
      levelKm: 0.5,
      atlasCols: 1,
      atlasRows: 1,
      atlasWidth: 2,
      atlasHeight: 2,
      atlasRgba: Uint8List(16),
      paletteRgba: Uint8List(256 * 2 * 4),
      tiltsDeg: Float32List.fromList([0.5]),
      echoLevels: 2,
    );
    return (
      grid: grid,
      section: (double ax, double ay, double bx, double by) {
        sections.add((ax, ay, bx, by));
        // 4 columns, 2 levels: echo at the bottom left.
        final rgba = Uint8List(4 * 2 * 4);
        rgba.setAll(4 * 4, [0, 200, 0, 255]);
        return CrossSectionDto(
          lengthKm: 1.5,
          width: 4,
          stepKm: 0.5,
          height: 2,
          levelKm: 0.5,
          rgba: rgba,
          maxDbz: 30,
          echoLevels: 1,
        );
      },
      release: () => released.add(epoch),
    );
  }
}

/// Lets the layer's real-time uploads finish until [done].
Future<void> settle(WidgetTester tester, bool Function() done) async {
  for (var i = 0; i < 100 && !done(); i++) {
    await tester.runAsync(
      () => Future<void>.delayed(const Duration(milliseconds: 10)),
    );
    await tester.pump();
  }
}

void main() {
  group('Storm3DCamera', () {
    test('looking straight down, the eye is above the target', () {
      const c = Storm3DCamera(
        targetKm: (10, 20),
        pitchDeg: 89,
        distanceKm: 100,
      );
      final (x, y, z) = c.eye;
      expect((x - 10).abs() < 2 && y < 20 && y > 17, isTrue, reason: '$x $y');
      expect(z, closeTo(100 * math.sin(89 * math.pi / 180), 1e-9));
    });

    test('looking north at 45°, the eye is south of and above it', () {
      const c = Storm3DCamera(targetKm: (0, 0), pitchDeg: 45, distanceKm: 100);
      final d = 100 / math.sqrt2;
      expectNear(c.eye, (0, -d, d));
      expectNear(c.right, (1, 0, 0));
      expectNear(c.up, (0, 1 / math.sqrt2, 1 / math.sqrt2));
      // Looking east: right is south.
      expectNear(c.copyWith(yawDeg: 90).right, (0, -1, 0));
    });

    test('a drag moves the ground with the pointer', () {
      const size = Size(800, 600);
      const c = Storm3DCamera(targetKm: (0, 0), pitchDeg: 90, distanceKm: 100);
      final k = 100 / Storm3DCamera.focal(size);
      // Dragging right moves the ground right: the camera looks further west.
      expect(
        c.pan(const Offset(10, 0), size).targetKm.$1,
        closeTo(-10 * k, 1e-9),
      );
      // Dragging down brings the ground towards the bottom: further north.
      final (_, north) = c
          .copyWith(pitchDeg: 89)
          .pan(const Offset(0, 10), size)
          .targetKm;
      expect(north, greaterThan(0));
    });

    test('a drag keeps the ground under the pointer, any way round', () {
      const size = Size(800, 600);
      for (final yaw in [0.0, 30.0, 90.0, 200.0, 315.0]) {
        for (final pitch in [25.0, 55.0, 85.0]) {
          final c = Storm3DCamera(
            targetKm: (20, -10),
            yawDeg: yaw,
            pitchDeg: pitch,
            distanceKm: 150,
          );
          // From the middle, where the target is.
          const from = Offset(400, 300);
          const delta = Offset(15, 0);
          final g = c.groundAt(from, size)!;
          final moved = c.pan(delta, size).project((g.$1, g.$2, 0), size)!;
          expect(
            (moved - (from + delta)).distance,
            lessThan(0.5),
            reason: 'yaw $yaw, pitch $pitch: $moved',
          );
        }
      }
    });

    test('a sideways orbit turns the ground with the pointer', () {
      const size = Size(800, 600);
      const c = Storm3DCamera(targetKm: (0, 0), pitchDeg: 40, distanceKm: 150);
      // A point on the near side, below the middle.
      final near = c.groundAt(const Offset(400, 450), size)!;
      final after = c.orbit(const Offset(30, 0)).project((
        near.$1,
        near.$2,
        0,
      ), size)!;
      expect(after.dx, greaterThan(400), reason: 'dragged right, moved right');
    });

    test('pitch and distance stay in range', () {
      const c = Storm3DCamera(targetKm: (0, 0), distanceKm: 100);
      expect(c.orbit(const Offset(0, 10000)).pitchDeg, 89);
      expect(c.orbit(const Offset(0, -10000)).pitchDeg, 2);
      expect(c.zoom(1e6).distanceKm, Storm3DCamera.minDistanceKm);
      expect(c.zoom(1e-6).distanceKm, Storm3DCamera.maxDistanceKm);
      expect(c.orbit(const Offset(-400, 0)).yawDeg, closeTo(240, 1e-9));
    });

    test('a point on the ground projects back to where it was tapped', () {
      const size = Size(800, 600);
      const c = Storm3DCamera(
        targetKm: (30, -20),
        yawDeg: 40,
        pitchDeg: 35,
        distanceKm: 200,
      );
      // The centre of the screen is the target.
      final (tx, ty) = c.groundAt(const Offset(400, 300), size)!;
      expect(tx, closeTo(30, 1e-6));
      expect(ty, closeTo(-20, 1e-6));
      for (final tap in const [Offset(120, 500), Offset(700, 260)]) {
        final (x, y) = c.groundAt(tap, size)!;
        final back = c.project((x, y, 0), size)!;
        expect((back - tap).distance, lessThan(1e-6), reason: '$tap');
      }
      // Above the horizon (the top of the view, looking 10° down with a 50°
      // field): nothing; behind the camera: nothing.
      expect(
        c.copyWith(pitchDeg: 10).groundAt(const Offset(400, 0), size),
        isNull,
      );
      final (ex, ey, _) = c.eye;
      final (fx, fy, _) = c.forward;
      expect(c.project((ex - fx * 1000, ey - fy * 1000, 0), size), isNull);
    });

    test('from the 2D view: the same centre, about the same area', () {
      final c = Storm3DCamera.fromMap(centreKm: (5, -5), kmAcross: 400);
      expect(c.targetKm, (5.0, -5.0));
      expect((c.yawDeg, c.pitchDeg), (0.0, 55.0));
      final across = 2 * c.distanceKm * math.tan(25 * math.pi / 180);
      expect(across, closeTo(400, 1e-6));
    });
  });

  group('Storm3DLayer', () {
    late FakeWatches watches;
    late List<String> loaded;
    late Storm3DLayer layer;

    setUp(() {
      watches = FakeWatches();
      loaded = [];
      layer = Storm3DLayer(
        open: watches.open,
        mode: Storm3DMode.echoTops,
        load: (path) async {
          loaded.add(path);
          return RadarSweepResource.create(mockFrame());
        },
      );
    });
    tearDown(() => layer.dispose());

    testWidgets('watches the echo tops only while on, at a WSR-88D', (
      tester,
    ) async {
      layer.follow(site: 'KTBW');
      expect(watches.opened, isEmpty, reason: 'off by default');
      layer.toggle();
      expect(watches.opened, ['live://KTBW/EET']);
      layer.toggle();
      expect(watches.streams, isEmpty, reason: 'hidden: nothing watched');

      layer
        ..follow(site: 'TTPA', tdwr: true)
        ..toggle();
      expect(layer.available, isFalse);
      expect(layer.unavailableReason, '3D needs a WSR-88D');
      expect(watches.opened, ['live://KTBW/EET'], reason: 'no TDWR watch');
    });

    testWidgets('frames take their volume\'s heights, or the newest '
        'within 10 minutes', (tester) async {
      layer
        ..follow(site: 'KTBW')
        ..toggle();
      final liveBefore = RadarSweepResource.liveCount;
      watches.send('KTBW', 'EET', [1000, 1300]);
      // The uploads finish on real time; the layer's callbacks on the
      // test's.
      for (var i = 0; i < 100 && layer.volumes.length < 2; i++) {
        await tester.runAsync(
          () => Future<void>.delayed(const Duration(milliseconds: 10)),
        );
        await tester.pump();
      }
      expect(loaded, ['/cache/EET/1000', '/cache/EET/1300']);
      expect(layer.volumes, [1000, 1300]);
      expect(layer.heightsFor(1000), isNotNull);
      expect(identical(layer.heightsFor(1500), layer.heightsFor(1300)), isTrue);
      expect(layer.heightsFor(1300 + 601), isNull, reason: 'too old');
      expect(layer.heightsFor(900), isNull, reason: 'none older');

      layer.toggle();
      expect(layer.heightsFor(1300), isNull, reason: 'hidden');
      expect(
        RadarSweepResource.liveCount,
        liveBefore,
        reason: 'hiding releases the heights',
      );
    });
  });

  group('Storm3DLayer, reflectivity', () {
    late FakeLevel2 bucket;
    late FakeWatches watches;
    late Storm3DLayer layer;

    setUp(() {
      bucket = FakeLevel2();
      watches = FakeWatches();
      layer = Storm3DLayer(
        open: watches.open,
        level2: bucket,
        mode: Storm3DMode.reflectivity,
        volumePoll: const Duration(minutes: 2),
      );
    });

    testWidgets('loads the newest volume while on, and newer ones as they '
        'come', (tester) async {
      addTearDown(layer.dispose);
      bucket.days['today']!.addAll([('a', 100), ('b', 400)]);
      layer.follow(site: 'KTBW');
      expect(bucket.requests, isEmpty, reason: 'off by default');
      layer.toggle();
      expect(watches.opened, isEmpty, reason: 'no echo tops watch');
      expect(layer.volumeStatus, Storm3DVolumeStatus.loading);
      await settle(tester, () => layer.volume != null);
      expect(layer.volume?.scanEpoch, 400);
      expect(layer.volumeStatus, Storm3DVolumeStatus.ready);
      expect(bucket.requests, ['list:today:KTBW:', 'get:b']);

      // Nothing newer: one small listing after the known key.
      await tester.pump(const Duration(minutes: 2));
      await settle(tester, () => false);
      expect(bucket.requests.sublist(2), ['list:today:KTBW:b']);

      // A new volume replaces the old.
      final first = layer.volume;
      bucket.days['today']!.add(('c', 700));
      await tester.pump(const Duration(minutes: 2));
      await settle(tester, () => layer.volume?.scanEpoch == 700);
      expect(bucket.built, [400, 700]);
      expect(identical(layer.volume, first), isFalse);

      layer.toggle();
      expect(layer.volume, isNull, reason: 'hidden');
      expect(layer.volumeStatus, Storm3DVolumeStatus.off);
      final polls = bucket.requests.length;
      await tester.pump(const Duration(minutes: 5));
      expect(bucket.requests.length, polls, reason: 'hidden: no polling');
    });

    testWidgets('early in the day, yesterday\'s newest', (tester) async {
      addTearDown(layer.dispose);
      bucket.days['yesterday']!.add(('y', 50));
      layer
        ..follow(site: 'KTBW')
        ..toggle();
      await settle(tester, () => layer.volume != null);
      expect(layer.volume?.scanEpoch, 50);
      expect(bucket.requests, [
        'list:today:KTBW:',
        'list:yesterday:KTBW:',
        'get:y',
      ]);
    });

    testWidgets('says when there is no volume, or it fails', (tester) async {
      addTearDown(layer.dispose);
      layer
        ..follow(site: 'KTBW')
        ..toggle();
      await settle(tester, () => false);
      expect(layer.volumeStatus, Storm3DVolumeStatus.none);

      bucket
        ..days['today']!.add(('a', 100))
        ..failVolumes = true;
      await tester.pump(const Duration(minutes: 2));
      await settle(tester, () => false);
      expect(layer.volumeStatus, Storm3DVolumeStatus.failed);

      bucket.failVolumes = false;
      await tester.pump(const Duration(minutes: 2));
      await settle(tester, () => layer.volume != null);
      expect(layer.volumeStatus, Storm3DVolumeStatus.ready);
    });

    testWidgets('another radar starts over; the echo tops mode drops it', (
      tester,
    ) async {
      addTearDown(layer.dispose);
      bucket.days['today']!.add(('a', 100));
      layer
        ..follow(site: 'KTBW')
        ..toggle();
      await settle(tester, () => layer.volume != null);
      layer.follow(site: 'KMLB');
      expect(layer.volume, isNull);
      expect(layer.volumeStatus, Storm3DVolumeStatus.loading);
      await settle(tester, () => layer.volume != null);
      expect(bucket.requests.last, 'get:a');
      expect(bucket.requests, contains('list:today:KMLB:'));

      final modes = <Storm3DMode>[];
      layer
        ..onMode = modes.add
        ..setMode(Storm3DMode.echoTops);
      expect(layer.volume, isNull);
      expect(watches.opened, ['live://KMLB/EET']);
      expect(modes, [Storm3DMode.echoTops]);
      layer.restoreMode('reflectivity');
      expect(layer.mode, Storm3DMode.reflectivity);
      expect(modes, [Storm3DMode.echoTops], reason: 'restoring saves nothing');
      layer.restoreMode('nonsense');
      expect(layer.mode, Storm3DMode.reflectivity);
    });

    testWidgets('surfaces: the same volume, at the levels switched on', (
      tester,
    ) async {
      addTearDown(layer.dispose);
      bucket.days['today']!.add(('a', 100));
      layer
        ..follow(site: 'KTBW')
        ..toggle();
      await settle(tester, () => layer.volume != null);
      final volume = layer.volume;
      expect(volume?.section, isNotNull, reason: 'cuts are kept');

      layer.setMode(Storm3DMode.surfaces);
      expect(identical(layer.volume, volume), isTrue, reason: 'no reload');
      expect(layer.surfaces, [30, 45, 60]);
      var notes = 0;
      layer.addListener(() => notes++);
      layer
        ..toggleSurface(30)
        ..toggleSurface(60);
      expect(layer.surfaces, [45]);
      layer.toggleSurface(60);
      expect(layer.surfaces, [45, 60]);
      layer.toggleSurface(50);
      expect(layer.surfaces, [45, 60], reason: 'not a surface level');
      expect(notes, 3);

      // The drawn height: clamped, saved when set, not when restored.
      final saved = <double>[];
      layer.onExaggeration = saved.add;
      expect(layer.exaggeration, 3);
      layer
        ..setExaggeration(6)
        ..setExaggeration(40)
        ..restoreExaggeration(2);
      expect(saved, [6, 10]);
      expect(layer.exaggeration, 2);

      // The grid behind the cuts is released with the volume.
      expect(bucket.released, isEmpty);
      layer.setMode(Storm3DMode.echoTops);
      expect(bucket.released, [100]);
    });

    testWidgets('the mode is saved', (tester) async {
      addTearDown(layer.dispose);
      final prefs = AppPrefs(MemoryStore({}));
      await prefs.load();
      expect(prefs.storm3dMode, isNull);
      await prefs.setStorm3dMode('echoTops');
      await prefs.setStorm3dHeight(4.5);
      final again = AppPrefs(prefs.store);
      await again.load();
      expect(again.storm3dMode, 'echoTops');
      expect(again.storm3dHeight, 4.5);
    });
  });

  test('a replay polls for volumes every two simulated minutes', () {
    expect(Storm3DLayer.replayVolumePoll(0), const Duration(minutes: 2));
    expect(Storm3DLayer.replayVolumePoll(1), const Duration(minutes: 2));
    expect(Storm3DLayer.replayVolumePoll(4), const Duration(seconds: 30));
    expect(Storm3DLayer.replayVolumePoll(10), const Duration(seconds: 12));
    expect(Storm3DLayer.replayVolumePoll(60), const Duration(seconds: 10));
  });

  group('switches', () {
    Future<Storm3DLayer> pumpToolbar(
      WidgetTester tester, {
      bool tdwr = false,
    }) async {
      final layer = Storm3DLayer(open: FakeWatches().open)
        ..follow(site: tdwr ? 'TTPA' : 'KTBW', tdwr: tdwr);
      addTearDown(layer.dispose);
      await tester.pumpWidget(
        MaterialApp(
          home: Storm3DScope(
            layer: layer,
            child: RadarInfoShortcuts(
              config: ValueNotifier(testAnnotationConfig),
              child: const Scaffold(body: Center(child: Storm3DButton())),
            ),
          ),
        ),
      );
      return layer;
    }

    testWidgets('D and the button toggle 3D', (tester) async {
      final layer = await pumpToolbar(tester);
      await tester.sendKeyEvent(LogicalKeyboardKey.keyD);
      await tester.pump();
      expect(layer.visible, isTrue);
      expect(
        tester
            .widget<IconButton>(find.byKey(const Key('storm3dButton')))
            .tooltip,
        '2D view (D)',
      );
      await tester.tap(find.byKey(const Key('storm3dButton')));
      await tester.pump();
      expect(layer.visible, isFalse);
    });

    testWidgets('the compact toolbar has 3D in its menu', (tester) async {
      final layer = Storm3DLayer(open: FakeWatches().open)
        ..follow(site: 'KTBW');
      addTearDown(layer.dispose);
      await tester.pumpWidget(
        MaterialApp(
          home: Storm3DScope(
            layer: layer,
            child: const Scaffold(
              body: Align(
                alignment: Alignment.topRight,
                child: AppMenu(storm3d: true),
              ),
            ),
          ),
        ),
      );
      await tester.tap(find.byKey(const Key('appMenu')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('storm3dMenuItem')));
      await tester.pumpAndSettle();
      expect(layer.visible, isTrue);
    });

    testWidgets('at a TDWR the button is disabled and D does nothing', (
      tester,
    ) async {
      final layer = await pumpToolbar(tester, tdwr: true);
      final button = tester.widget<IconButton>(
        find.byKey(const Key('storm3dButton')),
      );
      expect(button.onPressed, isNull);
      expect(button.tooltip, '3D needs a WSR-88D');
      await tester.sendKeyEvent(LogicalKeyboardKey.keyD);
      expect(layer.visible, isFalse);
    });
  });

  testWidgets('the 3D view draws and moves its camera with gestures', (
    tester,
  ) async {
    final cameras = <Storm3DCamera>[];
    const start = Storm3DCamera(targetKm: (0, 0), distanceKm: 300);
    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: Storm3DView(
          initialCamera: start,
          heights: null,
          ground: null,
          onCamera: cameras.add,
        ),
      ),
    );
    // The shader loads.
    for (var i = 0; i < 100; i++) {
      await tester.runAsync(
        () => Future<void>.delayed(const Duration(milliseconds: 10)),
      );
      await tester.pump();
      final paint = tester.widget<CustomPaint>(
        find.byKey(const Key('storm3dCanvas')),
      );
      if (paint.painter != null) break;
    }
    expect(
      tester
          .widget<CustomPaint>(find.byKey(const Key('storm3dCanvas')))
          .painter,
      isA<Storm3DPainter>(),
    );
    expect(find.byKey(const Key('storm3dNoHeights')), findsOneWidget);

    await tester.drag(find.byType(Storm3DView), const Offset(60, 0));
    expect(cameras.last.targetKm.$1, lessThan(0), reason: 'a drag pans');
    expect(cameras.last.yawDeg, 0);

    final state = tester.state<Storm3DViewState>(find.byType(Storm3DView));
    await tester.drag(
      find.byType(Storm3DView),
      const Offset(60, 0),
      kind: PointerDeviceKind.mouse,
      buttons: kSecondaryMouseButton,
    );
    expect(state.camera.yawDeg, isNot(0), reason: 'a right drag orbits');

    final orbited = state.camera;
    for (final button in [kBackMouseButton, kForwardMouseButton]) {
      await tester.drag(
        find.byType(Storm3DView),
        const Offset(60, 0),
        kind: PointerDeviceKind.mouse,
        buttons: button,
      );
      expect(state.camera, orbited, reason: 'button $button is not a drag');
    }

    // The mode switch: echo tops lit, reflectivity asks.
    final modes = <Storm3DMode>[];
    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: Storm3DView(
          initialCamera: start,
          heights: null,
          ground: null,
          onCamera: cameras.add,
          onMode: modes.add,
        ),
      ),
    );
    await tester.tap(find.byKey(const Key('storm3dMode.reflectivity')));
    expect(modes, [Storm3DMode.reflectivity]);
    await tester.tap(find.byKey(const Key('storm3dMode.echoTops')));
    expect(modes, [Storm3DMode.reflectivity], reason: 'already shown');

    // Reflectivity: the volume's shader, and what it's waiting for.
    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: Storm3DView(
          initialCamera: start,
          heights: null,
          ground: null,
          mode: Storm3DMode.reflectivity,
          volumeStatus: Storm3DVolumeStatus.loading,
          onCamera: cameras.add,
          onMode: modes.add,
        ),
      ),
    );
    expect(
      tester
          .widget<CustomPaint>(find.byKey(const Key('storm3dCanvas')))
          .painter,
      isA<Storm3DVolumePainter>(),
    );
    expect(find.text('Loading the newest volume scan'), findsOneWidget);

    // Double tap: back to the start.
    await tester.tap(find.byType(Storm3DView));
    await tester.pump(const Duration(milliseconds: 50));
    await tester.tap(find.byType(Storm3DView));
    await tester.pump(const Duration(milliseconds: 400));
    expect(state.camera, start);
  });

  testWidgets('the 3D view\'s surfaces and cross-section', (tester) async {
    // Small: the test renderer runs the volume shader on the CPU.
    tester.view
      ..physicalSize = const Size(400, 300)
      ..devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final bucket = FakeLevel2()..days['today']!.add(('a', 100));
    final volume = await tester.runAsync(
      () async => Storm3DVolume.create(
        await bucket.build(Uint8List.fromList(utf8.encode('100'))),
      ),
    );
    addTearDown(volume!.dispose);
    const start = Storm3DCamera(targetKm: (0, 0), distanceKm: 300);
    final toggled = <int>[];
    final heights = <double>[];
    Widget view(Storm3DMode mode, {List<int> surfaces = const [30, 45, 60]}) =>
        Directionality(
          textDirection: TextDirection.ltr,
          child: Storm3DView(
            initialCamera: start,
            heights: null,
            ground: null,
            mode: mode,
            volume: volume,
            volumeStatus: Storm3DVolumeStatus.ready,
            onMode: (_) {},
            surfaces: surfaces,
            onSurface: toggled.add,
            exaggeration: 3,
            onExaggeration: heights.add,
          ),
        );
    await tester.pumpWidget(view(Storm3DMode.reflectivity));
    for (var i = 0; i < 100; i++) {
      await tester.runAsync(
        () => Future<void>.delayed(const Duration(milliseconds: 10)),
      );
      await tester.pump();
      final paint = tester.widget<CustomPaint>(
        find.byKey(const Key('storm3dCanvas')),
      );
      if (paint.painter != null) break;
    }
    Storm3DVolumePainter painter() =>
        tester
                .widget<CustomPaint>(find.byKey(const Key('storm3dCanvas')))
                .painter!
            as Storm3DVolumePainter;
    expect(painter().surfaces, isNull, reason: 'the cloud');
    expect(find.byKey(const Key('storm3dSurface.30')), findsNothing);

    // Surfaces: chips for each level, the painter drawing those on.
    await tester.pumpWidget(view(Storm3DMode.surfaces, surfaces: [45, 60]));
    expect(painter().surfaces, [45, 60]);
    await tester.tap(find.byKey(const Key('storm3dSurface.30')));
    expect(toggled, [30]);

    // The cross-section: two taps, the cut between them in a panel.
    final state = tester.state<Storm3DViewState>(find.byType(Storm3DView));
    await tester.tap(find.byKey(const Key('storm3dSection')));
    await tester.pump();
    expect(find.text('Tap where the cross-section starts'), findsOneWidget);
    final centre = tester.getCenter(find.byType(Storm3DView));
    await tester.tapAt(centre + const Offset(-100, -20));
    await tester.pump();
    expect(find.text('Tap where it ends'), findsOneWidget);
    expect(find.text('A'), findsOneWidget);
    expect(painter().section, isNotNull, reason: 'the first end marked');
    await tester.tapAt(centre + const Offset(120, -60));
    await tester.pump();
    expect(bucket.sections, hasLength(1));
    final (ax, ay, bx, by) = bucket.sections.single;
    expect(ax, lessThan(bx), reason: 'A west of B');
    expect(ay, lessThan(by), reason: 'A nearer the camera, south of B');
    expect(state.section, ((ax, ay), (bx, by)));
    expect(painter().section, state.section);
    expect(find.text('B'), findsOneWidget);
    expect(find.byKey(const Key('storm3dSectionPanel')), findsOneWidget);
    expect(find.text('Cross-section A to B, 2 km, max 30 dBZ'), findsOneWidget);
    CrossSectionPainter chart() =>
        tester
                .widget<CustomPaint>(
                  find.descendant(
                    of: find.byKey(const Key('storm3dSectionPanel')),
                    matching: find.byType(CustomPaint),
                  ),
                )
                .painter!
            as CrossSectionPainter;
    for (var i = 0; i < 100 && chart().image == null; i++) {
      await tester.runAsync(
        () => Future<void>.delayed(const Duration(milliseconds: 10)),
      );
      await tester.pump();
    }
    expect(chart().image, isNotNull, reason: 'the cut uploaded');

    // Dragging B moves it and cuts again as it goes.
    final b = state.camera.project((bx, by, 0), const Size(400, 300))!;
    final cuts = bucket.sections.length;
    final drag = await tester.startGesture(
      tester.getTopLeft(find.byType(Storm3DView)) + b,
    );
    for (var i = 0; i < 6; i++) {
      await drag.moveBy(const Offset(-12, 0));
      await tester.pump();
    }
    await drag.up();
    await tester.pump(const Duration(milliseconds: 400)); // no double tap
    expect(bucket.sections.length, greaterThan(cuts + 1), reason: 'live');
    final (_, _, bx2, _) = bucket.sections.last;
    expect(bx2, lessThan(bx), reason: 'B moved west');
    expect(state.section!.$1, (ax, ay), reason: 'A stayed');
    expect(state.camera, start, reason: 'the drag moved B, not the camera');

    // Close: the panel and the marks go.
    await tester.tap(find.byKey(const Key('storm3dSectionClose')));
    await tester.pump();
    expect(find.byKey(const Key('storm3dSectionPanel')), findsNothing);
    expect(state.section, isNull);
    expect(painter().section, isNull);

    // The height slider (above where the panel was): its label, and a tap near its end asks for more.
    expect(find.text('Height ×3'), findsOneWidget);
    final slider = find.byKey(const Key('storm3dHeight'));
    await tester.tapAt(tester.getRect(slider).centerRight - const Offset(2, 0));
    expect(heights.single, closeTo(10, 0.5));

    // Echo tops: no cross-section to take.
    await tester.pumpWidget(view(Storm3DMode.echoTops));
    expect(find.byKey(const Key('storm3dSection')), findsNothing);
  });

  testWidgets('the 3D controls make room for the info blocks over them', (
    tester,
  ) async {
    late Storm3DInfoRoom portrait, landscape, large;
    await tester.pumpWidget(
      Builder(
        builder: (context) {
          portrait = Storm3DInfoRoom.of(context, const Size(412, 915));
          landscape = Storm3DInfoRoom.of(context, const Size(915, 412));
          return MediaQuery(
            data: const MediaQueryData(textScaler: TextScaler.linear(1.5)),
            child: Builder(
              builder: (context) {
                large = Storm3DInfoRoom.of(context, const Size(412, 915));
                return const SizedBox();
              },
            ),
          );
        },
      ),
    );
    // Portrait: below the three-line times block, right of the legend.
    const times = 2 * kInfoPadding + 3 * kInfoFontSize * kInfoLineHeight;
    expect(portrait.narrow, isTrue);
    expect(portrait.controls.top, closeTo(2 * kInfoMargin + times, 0.01));
    expect(portrait.controls.left, greaterThan(Storm3DInfoRoom.legendWidth));
    expect(large.controls.top, greaterThan(portrait.controls.top));
    // Landscape: between the top blocks, as before.
    expect(landscape.narrow, isFalse);
    expect(landscape.controls.top, 8);
    // Either way the panel sits above the two-line status block.
    const status = 2 * kInfoPadding + 2 * kInfoFontSize * kInfoLineHeight;
    expect(landscape.bottom, closeTo(2 * kInfoMargin + status, 0.01));
    expect(Storm3DInfoRoom.none.bottom, 0);
  });
}
