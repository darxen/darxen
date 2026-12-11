import 'dart:async';

import 'package:darxen/src/rust/api/annotation.dart';
import 'package:darxen/src/rust/api/live.dart';
import 'package:darxen/widgets/live_radar.dart';
import 'package:darxen/widgets/loop_control_bar.dart';
import 'package:material_ui/material_ui.dart';
import 'package:flutter_test/flutter_test.dart';

/// Frames `f<first>` … `f<last>`, scanned five minutes apart.
List<LiveFrameInfo> window(int first, int last) => [
  for (var i = first; i <= last; i++)
    LiveFrameInfo(
      path: '/cache/f$i.sn',
      scanTimeEpoch: 1794931200 + 300 * i,
      seq: i,
      cut: FrameCut.unknown,
      sailsIndex: 0,
    ),
];

LiveUpdate update(
  List<LiveFrameInfo> frames, {
  bool offline = false,
  String? error,
  LiveErrorKind? errorKind,
}) => LiveUpdate(
  noFrames: false,
  site: 'KTBW',
  product: 'N0Q',
  frames: frames,
  newFrames: 1,
  nextCheckEpoch: 1794931200 + 3600,
  transport: 'HTTPS',
  transportFallback: false,
  offline: offline,
  error: error,
  errorKind: errorKind,
);

const testAnnotationConfig = AnnotationConfig(
  time: TimeDisplay.utc,
  velocityUnits: VelocityUnits.knots,
  showSite: true,
  showTimes: true,
  showProduct: true,
  showLegend: true,
  showSails: false,
);

void main() {
  late StreamController<LiveUpdate> updates;
  late LiveRadarController controller;
  late int disposed;
  late int notifications;

  setUp(() {
    updates = StreamController<LiveUpdate>();
    disposed = 0;
    notifications = 0;
    controller = LiveRadarController(
      updates.stream,
      label: 'KTBW N0Q',
      onDispose: () => disposed++,
    )..addListener(() => notifications++);
  });

  /// Delivers [u] and lets the stream listener run.
  Future<void> send(LiveUpdate u) async {
    updates.add(u);
    await Future<void>.delayed(Duration.zero);
  }

  test('starts empty and follows the newest frame', () async {
    expect(controller.selectedPath, isNull);
    expect(controller.followLatest, isTrue);

    await send(update(window(0, 4)));
    expect(controller.selectedPath, '/cache/f4.sn');
    await send(update(window(1, 5)));
    expect(controller.selectedIndex, 4);
    expect(controller.selectedPath, '/cache/f5.sn');
    expect(controller.lastUpdate!.frames, hasLength(5));
    expect(notifications, 2);
  });

  test(
    'a pinned frame survives updates while it stays in the window',
    () async {
      await send(update(window(0, 4)));
      controller.select(2);
      expect(controller.followLatest, isFalse);
      expect(controller.selectedPath, '/cache/f2.sn');

      await send(update(window(1, 5)));
      expect(
        controller.selectedPath,
        '/cache/f2.sn',
        reason: 'same frame, new index',
      );
      expect(controller.selectedIndex, 1);
      expect(controller.followLatest, isFalse);

      controller.select(4);
      expect(
        controller.followLatest,
        isTrue,
        reason: 'selecting the newest resumes following',
      );
      await send(update(window(2, 6)));
      expect(controller.selectedPath, '/cache/f6.sn');
    },
  );

  test(
    'a pinned frame that drops out of the window falls back to the oldest',
    () async {
      await send(update(window(0, 4)));
      controller.select(0);
      await send(update(window(3, 7)));
      expect(controller.selectedIndex, 0);
      expect(controller.selectedPath, '/cache/f3.sn');
      expect(controller.followLatest, isFalse);
    },
  );

  test('select clamps and ignores an empty window', () async {
    controller.select(3);
    expect(notifications, 0);
    await send(update(window(0, 2)));
    controller.select(99);
    expect(controller.selectedIndex, 2);
    controller.select(-5);
    expect(controller.selectedIndex, 0);
  });

  test('dispose cancels the stream and calls onDispose once', () async {
    controller.dispose();
    expect(disposed, 1);
    expect(updates.hasListener, isFalse);
  });

  test('labels come from the URI', () {
    expect(liveSourceLabel('live://ktbw/n0q'), 'KTBW N0Q');
    expect(liveSourceLabel('live://KTBW/'), 'KTBW');
  });

  group('LiveRadarViewport', () {
    testWidgets('shows loading, then the error when nothing is cached', (
      tester,
    ) async {
      // The control bar is docked from the start: it needs a MaterialApp.
      await tester.pumpWidget(
        MaterialApp(
          home: LiveRadarViewport(
            controller: controller,
            config: ValueNotifier(testAnnotationConfig),
          ),
        ),
      );
      expect(find.text('Loading KTBW N0Q…'), findsOneWidget);
      expect(
        find.byType(LoopControlBar),
        findsOneWidget,
        reason: 'the bar is there before any frame',
      );

      updates.add(
        update(
          const [],
          offline: true,
          error: 'LIST: connection refused',
          errorKind: LiveErrorKind.unreachable,
        ),
      );
      await tester.pump();
      await tester.pump();
      // In plain words, with the technical text behind Details.
      expect(
        find.textContaining(
          "Couldn't reach the radar server. Check your connection.",
        ),
        findsWidgets,
      );
      expect(find.textContaining('connection refused'), findsNothing);
      expect(find.byKey(const Key('frameError')), findsWidgets);
    });
  });
}
