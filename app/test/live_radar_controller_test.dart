import 'dart:async';

import 'package:darxen/src/rust/api/live.dart';
import 'package:darxen/widgets/live_radar.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';

/// Frames `f<first>` … `f<last>`, scanned five minutes apart.
List<LiveFrameInfo> window(int first, int last) => [
  for (var i = first; i <= last; i++)
    LiveFrameInfo(path: '/cache/f$i.sn', scanTimeEpoch: 1794931200 + 300 * i, seq: i),
];

LiveUpdate update(List<LiveFrameInfo> frames, {bool offline = false, String? error}) => LiveUpdate(
  site: 'KTBW',
  product: 'N0Q',
  frames: frames,
  newFrames: 1,
  nextCheckEpoch: 1794931200 + 3600,
  offline: offline,
  error: error,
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
    controller = LiveRadarController(updates.stream, label: 'KTBW N0Q', onDispose: () => disposed++)
      ..addListener(() => notifications++);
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

  test('a pinned frame survives updates while it stays in the window', () async {
    await send(update(window(0, 4)));
    controller.select(2);
    expect(controller.followLatest, isFalse);
    expect(controller.selectedPath, '/cache/f2.sn');

    await send(update(window(1, 5)));
    expect(controller.selectedPath, '/cache/f2.sn', reason: 'same frame, new index');
    expect(controller.selectedIndex, 1);
    expect(controller.followLatest, isFalse);

    controller.select(4);
    expect(controller.followLatest, isTrue, reason: 'selecting the newest resumes following');
    await send(update(window(2, 6)));
    expect(controller.selectedPath, '/cache/f6.sn');
  });

  test('a pinned frame that drops out of the window falls back to the oldest', () async {
    await send(update(window(0, 4)));
    controller.select(0);
    await send(update(window(3, 7)));
    expect(controller.selectedIndex, 0);
    expect(controller.selectedPath, '/cache/f3.sn');
    expect(controller.followLatest, isFalse);
  });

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
    expect(utcClock(DateTime.utc(2026, 11, 18, 14, 52, 31).millisecondsSinceEpoch ~/ 1000), '14:52Z');
  });

  group('LiveRadarViewport', () {
    /// Lets the stream deliver (a microtask), then rebuilds.
    Future<void> deliver(WidgetTester tester) async {
      await tester.pump();
      await tester.pump();
    }

    Widget host() => Directionality(
      textDirection: TextDirection.ltr,
      child: LiveRadarViewport(controller: controller),
    );

    testWidgets('shows loading, then the error when nothing is cached', (tester) async {
      await tester.pumpWidget(host());
      expect(find.text('Loading KTBW N0Q…'), findsOneWidget);

      updates.add(update(const [], error: 'LIST: connection refused'));
      await deliver(tester);
      expect(find.text('KTBW N0Q: LIST: connection refused'), findsOneWidget);
    });

    testWidgets('the status chip shows scan, next check and offline state', (tester) async {
      final frames = window(0, 2);
      await tester.pumpWidget(
        Directionality(
          textDirection: TextDirection.ltr,
          child: ListenableBuilder(
            listenable: controller,
            builder: (context, _) => LiveStatusChip(controller: controller),
          ),
        ),
      );
      expect(find.text('KTBW N0Q · loading…'), findsOneWidget);

      updates.add(update(frames, offline: true));
      await deliver(tester);
      final scan = utcClock(frames.last.scanTimeEpoch.toInt());
      final next = utcClock(1794931200 + 3600);
      expect(find.text('KTBW N0Q · $scan · next $next · offline (cached)'), findsOneWidget);
    });
  });
}
