import 'dart:math' as math;

import 'package:darxen/src/storm3d_feed.dart';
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

    // Double tap: back to the start.
    await tester.tap(find.byType(Storm3DView));
    await tester.pump(const Duration(milliseconds: 50));
    await tester.tap(find.byType(Storm3DView));
    await tester.pump(const Duration(milliseconds: 400));
    expect(state.camera, start);
  });
}
