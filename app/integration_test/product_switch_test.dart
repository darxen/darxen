import 'package:darxen/main.dart';
import 'package:darxen/src/rust/api/annotation.dart';
import 'package:darxen/src/rust/api/live.dart';
import 'package:darxen/src/rust/api/products.dart';
import 'package:darxen/src/rust/frb_generated.dart';
import 'package:darxen/widgets/loop_control_bar.dart';
import 'package:darxen/widgets/overlay_painter.dart';
import 'package:darxen/widgets/product_toolbar.dart';
import 'package:darxen/widgets/radar_geometry.dart';
import 'package:darxen/widgets/radar_loop.dart';
import 'package:darxen/widgets/radar_info_overlay.dart';
import 'package:darxen/widgets/radar_view.dart';
import 'package:darxen/widgets/radar_viewport.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:material_ui/material_ui.dart';

import '../test/site_switch_test.dart' show FakeSources;

/// A live KTBW ZDR scan: 300 km, where reflectivity reaches 460.
const _zdr = '../crates/darxen_core/tests/samples/zdr-159-sample.sn';

/// Every `mock://` path decodes to the mock sweep (KTBW, 0.5°, 460 km).
List<LiveFrameInfo> _frames(String prefix) => [
  for (var i = 0; i < 2; i++)
    LiveFrameInfo(
      path: 'mock://$prefix$i',
      scanTimeEpoch: 1794931200 + 300 * i,
      seq: i,
      cut: FrameCut.unknown,
      sailsIndex: 0,
    ),
];

Future<void> _waitUntil(WidgetTester tester, bool Function() condition) async {
  for (var i = 0; i < 400 && !condition(); i++) {
    await tester.runAsync(
      () => Future<void>.delayed(const Duration(milliseconds: 25)),
    );
    await tester.pump();
  }
  expect(condition(), isTrue, reason: 'condition never became true');
}

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  setUpAll(() async => RustLib.init());

  testWidgets(
    'a product switch keeps the site, map, view, scale and bar; the old picture stays until the new one',
    (tester) async {
      final fakes = FakeSources();
      final config = ValueNotifier(
        defaultAnnotationConfig().copyWith(time: TimeDisplay.utc),
      );
      await tester.pumpWidget(
        MaterialApp(
          home: Align(
            alignment: Alignment.topLeft,
            child: SizedBox(
              width: 800,
              height: 600,
              child: RadarHome(
                source: 'live://KTBW/N0Q',
                config: config,
                open: fakes.open,
              ),
            ),
          ),
        ),
      );
      RadarPainter? painter() => tester
          .widgetList<CustomPaint>(find.byType(CustomPaint))
          .map((p) => p.painter)
          .whereType<RadarPainter>()
          .firstOrNull;
      await fakes.send(tester, 'live://KTBW/N0Q', _frames('q'));
      await _waitUntil(tester, () => painter() != null);
      expect(find.byType(ProductToolbar), findsOneWidget);
      expect(
        find.text('Tilt 0.5° ▾'),
        findsOneWidget,
        reason: 'the real angle, from the frame',
      );

      final sweep = painter()!.sweep;
      final mapState = tester.state(find.byType(RadarView));
      final viewState = tester.state<RadarViewportState>(
        find.byType(RadarViewport),
      );
      // Zoomed in on a spot east of the radar, as a user comparing products would be.
      final controller = painter()!.view! as TransformationController;
      controller.value = viewMatrix(2.5, const Offset(-700, -300));
      await tester.pump();
      final view = controller.value.clone();
      final mapRect = tester.getRect(find.byType(RadarViewport));
      final barHeight = tester.getSize(find.byType(LoopControlBar)).height;
      expect(barHeight, kLoopBarHeight);
      RadarGeometry geometry() => RadarGeometry.fromView(
        mapRect.size,
        painter()!.viewRangeKm,
        controller.value,
      );
      final before = geometry();

      // ZDR reaches 300 km where reflectivity reaches 460.
      await tester.sendKeyEvent(LogicalKeyboardKey.digit5);
      await tester.pump();
      expect(fakes.opened.last.$1, 'live://KTBW/N0X');
      expect(
        find.text('Loading Differential reflectivity ~0.5°…'),
        findsOneWidget,
      );
      expect(painter()!.sweep, same(sweep), reason: 'the old picture stays');
      final chip = tester.widget<ProductChip>(
        find.byKey(ValueKey('chip-${Family.differentialReflectivity.name}')),
      );
      expect(chip.selected, isTrue);
      expect(
        tester.getRect(find.byType(RadarViewport)),
        mapRect,
        reason: 'loading does not resize the map',
      );

      // A single frame: the bar stays, with nothing to play.
      await fakes.send(tester, 'live://KTBW/N0X', [
        LiveFrameInfo(
          path: _zdr,
          scanTimeEpoch: 1794931800,
          seq: 0,
          cut: FrameCut.unknown,
          sailsIndex: 0,
        ),
      ]);
      await _waitUntil(tester, () => !identical(painter()?.sweep, sweep));
      expect(painter()!.sweep.frame.maxRangeKm, 300);
      expect(
        find.text('Loading Differential reflectivity ~0.5°…'),
        findsNothing,
      );
      expect(
        tester.state(find.byType(RadarView)),
        same(mapState),
        reason: 'the map is kept, not reloaded',
      );
      expect(tester.state(find.byType(RadarViewport)), same(viewState));
      expect(controller.value, view, reason: 'same site: the view stays put');
      final after = geometry();
      expect(
        after.pxPerKm,
        closeTo(before.pxPerKm, 1e-9),
        reason: 'the same scale, though the range differs',
      );
      expect(after.origin, before.origin);
      expect(
        tester.getRect(find.byType(RadarViewport)),
        mapRect,
        reason: 'one frame keeps the bar: same map size',
      );
      expect(
        tester.getSize(find.byType(LoopControlBar)).height,
        kLoopBarHeight,
      );

      // ` goes back at once: the warm product's frames are still decoded.
      final loop = tester.state<RadarLoopViewState>(find.byType(RadarLoopView));
      expect(
        loop.sweeps.paths,
        containsAll(['mock://q0', 'mock://q1']),
        reason: 'the warm frames are kept',
      );
      await tester.sendKeyEvent(LogicalKeyboardKey.backquote);
      await tester.pump();
      await tester.pump();
      expect(fakes.opened.length, 2, reason: 'no new watch');
      expect(
        painter()!.sweep,
        same(sweep),
        reason: 'the same decoded sweep: no reload',
      );
      expect(loop.sweeps.paths, contains(_zdr), reason: 'and ZDR is warm now');
      expect(geometry().pxPerKm, closeTo(before.pxPerKm, 1e-9));
      await tester.pumpWidget(const SizedBox());
    },
  );

  testWidgets(
    'a days-old cached product clears the radar, keeping the map, until fresh frames arrive',
    (tester) async {
      final fakes = FakeSources();
      final config = ValueNotifier(
        defaultAnnotationConfig().copyWith(time: TimeDisplay.utc),
      );
      await tester.pumpWidget(
        MaterialApp(
          home: Align(
            alignment: Alignment.topLeft,
            child: SizedBox(
              width: 800,
              height: 600,
              child: RadarHome(
                source: 'live://KTBW/N0Q',
                config: config,
                open: fakes.open,
              ),
            ),
          ),
        ),
      );
      CustomPaint? layer<T>() => tester
          .widgetList<CustomPaint>(find.byType(CustomPaint))
          .where((p) => p.painter is T)
          .firstOrNull;
      RadarPainter? painter() =>
          layer<RadarPainter>()?.painter as RadarPainter?;
      await fakes.send(tester, 'live://KTBW/N0Q', _frames('q'));
      await _waitUntil(tester, () => painter() != null);
      await _waitUntil(
        tester,
        () => find.byType(RadarLegend).evaluate().isNotEmpty,
      );
      final controller = painter()!.view! as TransformationController;
      controller.value = viewMatrix(2.5, const Offset(-700, -300));
      await tester.pump();
      final view = controller.value.clone();
      final mapState = tester.state(find.byType(RadarView));
      final overlay = tester.widget<CustomPaint>(
        find.byWidgetPredicate(
          (w) => w is CustomPaint && w.painter is OverlayPainter,
        ),
      );
      final mapRange = (overlay.painter! as OverlayPainter).maxRangeKm;

      // Velocity, last watched two days before the reflectivity on screen:
      // its cache-only first update is held back.
      await tester.sendKeyEvent(LogicalKeyboardKey.digit2);
      await tester.pump();
      await fakes.send(tester, 'live://KTBW/N0U', [
        for (var i = 0; i < 2; i++)
          LiveFrameInfo(
            path: 'mock://old$i',
            scanTimeEpoch: 1794931200 - 2 * 86400 + 300 * i,
            seq: i,
            cut: FrameCut.unknown,
            sailsIndex: 0,
          ),
      ], listed: false);
      await tester.pump();
      expect(painter(), isNull, reason: 'no sweep is painted');
      final map = tester.widget<CustomPaint>(
        find.byWidgetPredicate(
          (w) => w is CustomPaint && w.painter is OverlayPainter,
        ),
      );
      expect(
        (map.painter! as OverlayPainter).maxRangeKm,
        mapRange,
        reason: 'the map stays, at the same scale',
      );
      expect(controller.value, view, reason: 'and the same view');
      expect(
        tester.state(find.byType(RadarView)),
        same(mapState),
        reason: 'not reloaded',
      );
      expect(find.byType(RadarLegend), findsNothing);
      expect(find.text('—'), findsNWidgets(2), reason: 'site and time blocks');
      expect(find.text('Loading Velocity ~0.5°…'), findsOneWidget);
      expect(find.byKey(const Key('emptyTrack')), findsOneWidget);

      // The first listing brings fresh frames: shown.
      await fakes.send(tester, 'live://KTBW/N0U', _frames('u'));
      await _waitUntil(tester, () => painter() != null);
      expect(find.text('—'), findsNothing);
      expect(find.byKey(const Key('emptyTrack')), findsNothing);
      expect(controller.value, view);
      await tester.pumpWidget(const SizedBox());
    },
  );
}
