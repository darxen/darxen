import 'dart:async';

import 'package:darxen/src/rust/api/live.dart';
import 'package:darxen/widgets/live_radar.dart';
import 'package:darxen/widgets/radar_loop.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';

import 'radar_loop_player_test.dart' show FakePreloader, testDurations, window;

void main() {
  late FakePreloader preloader;

  setUp(() => preloader = FakePreloader());

  RadarLoopPlayer playerFor(LoopSource source) {
    final player = RadarLoopPlayer(
      source: source,
      preloader: preloader,
        durations: testDurations,
    );
    addTearDown(player.dispose);
    return player;
  }

  Future<void> start(WidgetTester tester, RadarLoopPlayer player) async {
    player.play();
    await tester.pump();
  }

  Future<void> wait(WidgetTester tester, int ms) =>
      tester.pump(Duration(milliseconds: ms));

  String path(RadarLoopPlayer p) => p.frames[p.index].path;

  testWidgets('open/open plays the whole window', (tester) async {
    final player = playerFor(StaticLoopSource(window(0, 3)));
    expect(
      (player.rangeStartIndex, player.rangeEndIndex, player.isTrimmed),
      (0, 3, false),
    );
    await start(tester, player);
    final seen = <String>[path(player)];
    // From the newest frame (paused there) an ordinary frame's time first.
    for (final ms in [250, 250, 250, 250, 1500]) {
      await wait(tester, ms);
      seen.add(path(player));
    }
    expect(seen, ['f3', 'f0', 'f1', 'f2', 'f3', 'f0']);
    player.pause();
  });

  testWidgets(
    'I and O pin a range: playback wraps inside it and dwells on its end',
    (tester) async {
      final player = playerFor(StaticLoopSource(window(0, 5)));
      await tester.pumpWidget(
        RadarLoopShortcuts(
          player: player,
          child: const Focus(autofocus: true, child: SizedBox()),
        ),
      );
      player.seek(1);
      await tester.sendKeyEvent(LogicalKeyboardKey.keyI);
      player.seek(3);
      await tester.sendKeyEvent(LogicalKeyboardKey.keyO);
      expect((player.trimStart, player.trimEnd), ('f1', 'f3'));
      expect((player.rangeStartIndex, player.rangeEndIndex), (1, 3));
      expect(loopLabel(player), '❚❚ 4/6 [2–4]');
      expect(preloader.prioritized, {'f1', 'f2', 'f3'});

      await start(tester, player);
      expect(loopLabel(player), '▶ 4/6 [2–4] · 1×');
      final seen = <String>[];
      for (final ms in [250, 250, 250, 1500]) {
        await wait(tester, ms);
        seen.add(path(player));
      }
      expect(seen, [
        'f1',
        'f2',
        'f3',
        'f1',
      ], reason: 'f3 is the end: it dwells 1.5 s, but not when played from');

      // Stepping may leave the range; only playback is confined.
      player.step(2);
      expect(path(player), 'f3');
      player.seek(5);
      expect(path(player), 'f5');

      await tester.sendKeyEvent(LogicalKeyboardKey.keyX);
      expect(
        (player.trimStart, player.trimEnd, player.isTrimmed),
        (null, null, false),
      );
      expect(player.rangeEndIndex, 5);
    },
  );

  testWidgets('play outside the range starts at the range start', (
    tester,
  ) async {
    final player = playerFor(StaticLoopSource(window(0, 5)));
    player.setTrimStart(1);
    player.setTrimEnd(2);
    player.seek(4);
    await start(tester, player);
    expect(path(player), 'f1');
    player.pause();
  });

  test('handles that cross push each other along', () {
    final source = StaticLoopSource(window(0, 5));
    final player = RadarLoopPlayer(
      source: source,
      preloader: FakePreloader(),
        durations: testDurations,
    );
    addTearDown(player.dispose);
    player.setTrimStart(1);
    player.setTrimEnd(2);
    player.setTrimStart(4);
    expect((player.rangeStartIndex, player.rangeEndIndex), (4, 4));
    expect(player.trimEnd, 'f4');
    player.setTrimEnd(0);
    expect((player.rangeStartIndex, player.rangeEndIndex), (0, 0));
    expect(player.trimStart, isNull, reason: 'the oldest slot opens the start');
    player.setTrimEnd(5);
    expect(player.trimEnd, isNull, reason: 'the newest slot opens the end');
    player.setTrimStart(5);
    expect((player.rangeStartIndex, player.rangeEndIndex), (5, 5));
    expect(
      player.trimEnd,
      isNull,
      reason: 'pushed to the newest slot: still open',
    );
  });

  test('preloading takes the range first, newest first', () {
    final source = StaticLoopSource(window(0, 9), frameCount: 6);
    final player = RadarLoopPlayer(
      source: source,
      preloader: preloader,
        durations: testDurations,
    );
    addTearDown(player.dispose);
    player.setTrimStart(1); // f5
    player.setTrimEnd(2); // f6
    preloader.preloads.clear();
    player.setFrameCount(7); // window f3..f9: range f5..f6 at 2..3
    expect(preloader.preloads, ['f6', 'f5', 'f9', 'f8', 'f7', 'f4', 'f3']);
    expect(preloader.prioritized, {'f5', 'f6'});
  });

  group('live source', () {
    late StreamController<LiveUpdate> updates;
    late LiveRadarController controller;

    setUp(() {
      updates = StreamController<LiveUpdate>();
      controller = LiveRadarController(updates.stream);
    });
    tearDown(() => controller.dispose());

    Future<void> send(WidgetTester tester, List<LiveFrameInfo> frames) async {
      updates.add(
        LiveUpdate(
          noFrames: false,
          site: 'KTBW',
          product: 'N0Q',
          frames: frames,
          newFrames: 1,
          nextCheckEpoch: 0,
          transport: 'HTTPS',
          transportFallback: false,
          offline: false,
        ),
      );
      await tester.pump();
    }

    testWidgets('a new scan joins an open end, not a pinned one', (
      tester,
    ) async {
      await send(tester, window(0, 3));
      final player = playerFor(controller);
      player.setTrimStart(1);
      await send(tester, window(0, 4));
      expect(player.rangeEndIndex, 4, reason: 'open end follows the new scan');

      player.setTrimEnd(3);
      await send(tester, window(0, 5));
      expect(player.rangeEndIndex, 3);
      expect(player.frames[player.rangeEndIndex].path, 'f3');
    });

    testWidgets('a pinned start that leaves the window opens', (tester) async {
      await send(tester, window(0, 3));
      final player = playerFor(controller);
      player.setTrimStart(1);
      player.setTrimEnd(2);
      await send(tester, window(1, 4));
      expect(
        (player.trimStart, player.rangeStartIndex),
        ('f1', 0),
        reason: 'f1 is still there',
      );
      await send(tester, window(2, 5));
      expect(player.trimStart, isNull);
      expect(
        (player.rangeStartIndex, player.rangeEndIndex),
        (0, 0),
        reason: 'f2 is now the oldest',
      );
    });

    testWidgets('goLive opens the end and follows the newest scan', (
      tester,
    ) async {
      await send(tester, window(0, 3));
      final player = playerFor(controller);
      player.setTrimEnd(1);
      await start(tester, player);
      player.goLive();
      expect(
        (player.playing, player.trimEnd, path(player)),
        (false, null, 'f3'),
      );
      await send(tester, window(0, 4));
      expect(path(player), 'f4');
    });
  });
}
