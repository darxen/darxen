import 'dart:typed_data';

import 'package:darxen/main.dart';
import 'package:darxen/src/rust/api/annotation.dart';
import 'package:darxen/src/rust/api/live.dart';
import 'package:darxen/src/rust/frb_generated.dart';
import 'package:darxen/widgets/city_painter.dart';
import 'package:darxen/widgets/loop_control_bar.dart';
import 'package:darxen/widgets/overlay_painter.dart';
import 'package:darxen/widgets/radar_info_overlay.dart';
import 'package:darxen/widgets/radar_loop.dart';
import 'package:darxen/widgets/radar_view.dart';
import 'package:darxen/widgets/radar_viewport.dart';
import 'package:darxen/widgets/site_layer.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:material_ui/material_ui.dart';

import 'map_waits.dart';

/// Three distinct paths; every `mock://` path decodes to the mock sweep.
final _frames = [
  for (var i = 0; i < 3; i++)
    LiveFrameInfo(
      path: 'mock://loop$i',
      scanTimeEpoch: 300 * i,
      seq: 0,
      cut: FrameCut.unknown,
      sailsIndex: 0,
    ),
];

/// [child] in a 400 × 400 box inside a `MaterialApp` (the bar's buttons
/// and menus need one, as in the app).
Widget _host(Widget child) => MaterialApp(
  home: Align(
    alignment: Alignment.topLeft,
    child: SizedBox(width: 400, height: 400, child: child),
  ),
);

RadarPainter? radarPainterOrNull(WidgetTester tester) => tester
    .widgetList<CustomPaint>(find.byType(CustomPaint))
    .map((p) => p.painter)
    .whereType<RadarPainter>()
    .firstOrNull;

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

  RadarPainter radarPainter(WidgetTester tester) => radarPainterOrNull(tester)!;

  /// Pumps a 3-frame mock loop and waits until every frame is preloaded.
  Future<RadarLoopViewState> pumpLoop(WidgetTester tester) async {
    final source = StaticLoopSource(_frames);
    addTearDown(source.dispose);
    final config = ValueNotifier(defaultAnnotationConfig());
    await tester.pumpWidget(
      _host(RadarLoopView(source: source, config: config)),
    );
    final state = tester.state<RadarLoopViewState>(find.byType(RadarLoopView));
    await _waitUntil(
      tester,
      () => state.sweeps.length == 3 && radarPainterOrNull(tester) != null,
    );
    return state;
  }

  testWidgets(
    'preloaded frames swap in within one frame, and dispose releases them',
    (tester) async {
      final baseline = RadarSweepResource.liveCount;
      final state = await pumpLoop(tester);
      expect(
        RadarSweepResource.liveCount - baseline,
        3,
        reason: 'one GPU sweep per frame, no duplicates',
      );
      expect(
        radarPainter(tester).sweep,
        same(state.sweeps.ready('mock://loop2')),
        reason: 'newest shown first',
      );

      for (final (step, path) in [
        (-1, 'mock://loop1'),
        (-1, 'mock://loop0'),
        (2, 'mock://loop2'),
      ]) {
        state.player.step(step);
        await tester.pump(); // one frame, no async gap
        expect(
          radarPainter(tester).sweep,
          same(state.sweeps.ready(path)),
          reason: 'stepped to $path',
        );
      }
      expect(
        find.text('3/3'),
        findsOneWidget,
        reason: 'the loop label in the bottom-right block',
      );

      await tester.pumpWidget(const SizedBox());
      expect(state.sweeps.length, 0);
      expect(
        RadarSweepResource.liveCount,
        baseline,
        reason: 'every cached sweep released',
      );
    },
  );

  testWidgets(
    'scrubbing the timeline swaps the sweep slot by slot; the bar sits under the map',
    (tester) async {
      final state = await pumpLoop(tester);

      // The bar takes its height from the map instead of covering it.
      final viewport = tester.getRect(find.byType(RadarViewport));
      final bar = tester.getRect(find.byType(LoopControlBar));
      expect(bar.height, kLoopBarHeight);
      expect(viewport.height, 400 - kLoopBarHeight);
      expect(bar.top, viewport.bottom);

      final track = tester.getRect(find.byKey(LoopTimeline.trackKey));
      Offset slot(int i) =>
          Offset(track.left + (i + 0.5) * track.width / 3, track.center.dy);
      final gesture = await tester.startGesture(slot(0));
      await tester.pump();
      expect(
        radarPainter(tester).sweep,
        same(state.sweeps.ready('mock://loop0')),
      );
      for (final i in [1, 2, 1]) {
        await gesture.moveTo(slot(i));
        await tester.pump(); // one frame per slot
        expect(
          radarPainter(tester).sweep,
          same(state.sweeps.ready('mock://loop$i')),
          reason: 'slot $i',
        );
      }
      await gesture.up();
      expect(state.player.playing, isFalse);
      await tester.pumpWidget(const SizedBox());
    },
  );

  testWidgets(
    'loop steps repaint only the radar: map, cities, sites and legend stay cached',
    (tester) async {
      final state = await pumpLoop(tester);
      bool has<T>() => tester
          .widgetList<CustomPaint>(find.byType(CustomPaint))
          .any((p) => p.painter is T);
      await _waitUntil(
        tester,
        () => has<CityPainter>() && has<OverlayPainter>() && has<SitePainter>(),
      );
      await waitForMap(tester);
      await _waitUntil(
        tester,
        () => find.byType(RadarLegend).evaluate().isNotEmpty,
      );
      for (var i = 0; i < 5; i++) {
        await tester.pump(const Duration(milliseconds: 16));
      }

      RadarPainter.paintCount = 0;
      OverlayPainter.paintCount = 0;
      CityPainter.paintCount = 0;
      RadarLegend.paintCount = 0;
      SitePainter.paintCount = 0;
      var builds = 0;
      for (final step in [-1, -1, 2]) {
        state.player.step(step);
        await tester.pump();
        builds++;
      }
      // Playing: timer-driven steps (250 ms each from the oldest frame).
      state.player.first();
      await tester.pump();
      state.player.play();
      await tester.pump(const Duration(milliseconds: 250));
      await tester.pump(const Duration(milliseconds: 250));
      state.player.pause();
      await tester.pump();

      expect(
        RadarPainter.paintCount,
        greaterThanOrEqualTo(builds),
        reason: 'each step draws its sweep',
      );
      expect(
        OverlayPainter.paintCount,
        0,
        reason: 'the map layer stays cached',
      );
      expect(CityPainter.paintCount, 0, reason: 'cities stay cached');
      expect(SitePainter.paintCount, 0, reason: 'radar sites stay cached');
      expect(
        RadarLegend.paintCount,
        0,
        reason: 'same palette and ticks: legend untouched',
      );
      await tester.pumpWidget(const SizedBox());
    },
  );

  testWidgets('the timeline formats times as the overlay does', (tester) async {
    // 2026-11-18 03:22:22Z: the previous day in EST.
    const epoch = 1794971542;
    final info = FrameInfo(
      elevationNumber: 1,
      siteIcao: 'KTBW',
      productCode: 94,
      vcp: 215,
      operationalMode: 2,
      volumeScanEpoch: epoch,
      volumeScanNumber: 1,
      radarHeightFt: 0,
      scaleKind: ScaleKind.linear,
      scaleA: -32,
      scaleB: 0.5,
      scaleC: 0,
      scaleD: 0,
      scaleFlag: false,
      scaleFirstLevel: 0,
      scaleLastLevel: 0,
      scaleCodes: Uint16List(0),
    );
    for (final (offset, abbrev) in [
      (-5 * 3600, 'EST'),
      (-4 * 3600, ''),
      (5 * 3600 + 1800, 'IST'),
    ]) {
      for (final time in TimeDisplay.values) {
        final config = defaultAnnotationConfig().copyWith(time: time);
        final vt = annotateFrame(
          info: info,
          config: config,
          localOffsetSeconds: offset,
          localAbbrev: abbrev.isEmpty ? null : abbrev,
          cut: FrameCut.unknown,
          sailsIndex: 0,
        ).blocks.firstWhere((b) => b.corner == Corner.topRight).lines.first;
        expect(
          'VT ${formatScanTime(epoch, time, zoneAt: (_) => (offset, abbrev))}',
          vt,
          reason: '$time at UTC offset $offset',
        );
      }
    }
  });

  testWidgets('a directory plays as a loop, a file as a single view', (
    tester,
  ) async {
    final config = ValueNotifier(defaultAnnotationConfig());
    Future<void> show(String path) async {
      await tester.pumpWidget(_host(FileRadarHome(path: path, config: config)));
      await _waitUntil(tester, () => radarPainterOrNull(tester) != null);
    }

    await show('../crates/darxen_core/tests/fixtures');
    expect(find.byType(RadarLoopView), findsOneWidget);
    expect(
      radarPainterOrNull(tester)?.sweep.frame.siteId,
      'TPA',
      reason: 'the newest group',
    );
    expect(
      tester.getSize(find.byType(LoopControlBar)).height,
      kLoopBarHeight,
      reason: 'one frame: the bar stays, its controls disabled',
    );

    await show('../crates/darxen_core/tests/fixtures/p94r0-sample.sn');
    expect(find.byType(RadarLoopView), findsNothing);
    expect(find.byType(AnnotatedRadarViewport), findsOneWidget);
    expect(radarPainterOrNull(tester)?.sweep.frame.siteId, 'TBW');
    await tester.pumpWidget(const SizedBox());
  });
}
