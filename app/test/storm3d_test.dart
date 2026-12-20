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

  @override
  Future<VolumeGridDto> build(Uint8List bytes) async {
    final epoch = int.parse(utf8.decode(bytes));
    built.add(epoch);
    return VolumeGridDto(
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

    test('pitch and distance stay in range', () {
      const c = Storm3DCamera(targetKm: (0, 0), distanceKm: 100);
      expect(c.orbit(const Offset(0, 10000)).pitchDeg, 89);
      expect(c.orbit(const Offset(0, -10000)).pitchDeg, 10);
      expect(c.zoom(1e6).distanceKm, Storm3DCamera.minDistanceKm);
      expect(c.zoom(1e-6).distanceKm, Storm3DCamera.maxDistanceKm);
      expect(c.orbit(const Offset(400, 0)).yawDeg, closeTo(240, 1e-9));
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

    testWidgets('the mode is saved', (tester) async {
      addTearDown(layer.dispose);
      final prefs = AppPrefs(MemoryStore({}));
      await prefs.load();
      expect(prefs.storm3dMode, isNull);
      await prefs.setStorm3dMode('echoTops');
      final again = AppPrefs(prefs.store);
      await again.load();
      expect(again.storm3dMode, 'echoTops');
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
}
