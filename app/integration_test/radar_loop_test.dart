import 'package:darxen/main.dart';
import 'package:darxen/src/rust/api/annotation.dart';
import 'package:darxen/src/rust/api/live.dart';
import 'package:darxen/src/rust/frb_generated.dart';
import 'package:darxen/widgets/radar_info_overlay.dart';
import 'package:darxen/widgets/radar_loop.dart';
import 'package:darxen/widgets/radar_view.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';

/// Three distinct paths; every `mock://` path decodes to the mock sweep.
final _frames = [
  for (var i = 0; i < 3; i++)
    LiveFrameInfo(path: 'mock://loop$i', scanTimeEpoch: 300 * i, seq: 0),
];

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  setUpAll(() async => RustLib.init());

  RadarPainter radarPainter(WidgetTester tester) => tester
      .widgetList<CustomPaint>(find.byType(CustomPaint))
      .map((p) => p.painter)
      .whereType<RadarPainter>()
      .single;

  testWidgets(
    'preloaded frames swap in within one frame, and dispose releases them',
    (tester) async {
      final baseline = RadarSweepResource.liveCount;
      final source = StaticLoopSource(_frames);
      addTearDown(source.dispose);
      final config = ValueNotifier(defaultAnnotationConfig());
      await tester.pumpWidget(
        Directionality(
          textDirection: TextDirection.ltr,
          child: SizedBox(
            width: 400,
            height: 400,
            child: RadarLoopView(source: source, config: config),
          ),
        ),
      );
      final state = tester.state<RadarLoopViewState>(
        find.byType(RadarLoopView),
      );

      for (
        var i = 0;
        i < 400 &&
            (state.sweeps.length < 3 || radarPainterOrNull(tester) == null);
        i++
      ) {
        await tester.runAsync(
          () => Future<void>.delayed(const Duration(milliseconds: 25)),
        );
        await tester.pump();
      }
      expect(state.sweeps.length, 3, reason: 'every frame preloaded');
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
        find.text('❚❚ 3/3'),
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

  testWidgets('a directory plays as a loop, a file as a single view', (
    tester,
  ) async {
    final config = ValueNotifier(defaultAnnotationConfig());
    Future<void> show(String path) async {
      await tester.pumpWidget(
        Directionality(
          textDirection: TextDirection.ltr,
          child: SizedBox(
            width: 400,
            height: 400,
            child: FileRadarHome(path: path, config: config),
          ),
        ),
      );
      for (var i = 0; i < 400 && radarPainterOrNull(tester) == null; i++) {
        await tester.runAsync(
          () => Future<void>.delayed(const Duration(milliseconds: 25)),
        );
        await tester.pump();
      }
    }

    await show('../crates/darxen_core/tests/fixtures');
    expect(find.byType(RadarLoopView), findsOneWidget);
    expect(
      radarPainterOrNull(tester)?.sweep.frame.siteId,
      'TPA',
      reason: 'the newest group',
    );

    await show('../crates/darxen_core/tests/fixtures/p94r0-sample.sn');
    expect(find.byType(RadarLoopView), findsNothing);
    expect(find.byType(AnnotatedRadarViewport), findsOneWidget);
    expect(radarPainterOrNull(tester)?.sweep.frame.siteId, 'TBW');
    await tester.pumpWidget(const SizedBox());
  });
}

RadarPainter? radarPainterOrNull(WidgetTester tester) => tester
    .widgetList<CustomPaint>(find.byType(CustomPaint))
    .map((p) => p.painter)
    .whereType<RadarPainter>()
    .firstOrNull;
