import 'dart:async';

import 'package:darxen/src/rust/api/annotation.dart' show FrameCut;
import 'package:darxen/src/rust/api/live.dart';
import 'package:darxen/widgets/live_radar.dart';
import 'package:darxen/widgets/radar_loop.dart';
import 'package:darxen/widgets/sweep_cache.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';

/// Frames `f<first>` … `f<last>`, five minutes apart.
List<LiveFrameInfo> window(int first, int last) => [
  for (var i = first; i <= last; i++)
    LiveFrameInfo(
      path: 'f$i',
      scanTimeEpoch: 1794931200 + 300 * i,
      seq: i,
      cut: FrameCut.unknown,
      sailsIndex: 0,
    ),
];

/// The shared schedule, without FFI: 250 ms a frame, 1.5 s on the newest.
List<Duration> testDurations(List<int> scanTimes) => [
  for (var i = 0; i < scanTimes.length; i++)
    Duration(milliseconds: i == scanTimes.length - 1 ? 1500 : 250),
];

/// Everything is ready unless listed in [loading] or [broken]; a preload of
/// a loading frame completes when the test calls [finish], as a real load
/// would, and one of a broken frame fails.
class FakePreloader implements FramePreloader {
  final loading = <String>{};
  final broken = <String>{};
  final preloads = <String>[];
  final windows = <List<String>>[];
  final _pending = <String, Completer<void>>{};
  String? focused;

  @override
  bool isReady(String path) =>
      !loading.contains(path) && !broken.contains(path);

  @override
  Future<void> preload(String path) {
    preloads.add(path);
    if (broken.contains(path)) {
      return Future.error(StateError('$path: bzip2 decompression failed'));
    }
    if (isReady(path)) return Future.value();
    return (_pending[path] ??= Completer<void>()).future;
  }

  /// [path] has loaded.
  void finish(String path) {
    loading.remove(path);
    _pending.remove(path)?.complete();
  }

  @override
  void retainOnly(List<String> window) => windows.add(window);

  @override
  set focus(String? path) => focused = path;

  Set<String> prioritized = const {};

  @override
  set priority(Set<String> paths) => prioritized = paths;

  bool isPlaying = false;

  @override
  set playing(bool playing) => isPlaying = playing;
}

void main() {
  late FakePreloader preloader;

  setUp(() => preloader = FakePreloader());

  RadarLoopPlayer playerFor(LoopSource source) => RadarLoopPlayer(
    source: source,
    preloader: preloader,
    durations: testDurations,
  );

  /// Starts playback and lets the ticker take its first (zero) tick.
  Future<void> start(WidgetTester tester, RadarLoopPlayer player) async {
    player.play();
    await tester.pump();
  }

  Future<void> wait(WidgetTester tester, int ms) =>
      tester.pump(Duration(milliseconds: ms));

  testWidgets('preloads the window newest first and focuses the shown frame', (
    tester,
  ) async {
    final source = StaticLoopSource(window(0, 3));
    final player = playerFor(source);
    addTearDown(player.dispose);
    expect(preloader.windows.single, ['f0', 'f1', 'f2', 'f3']);
    expect(preloader.preloads, ['f3', 'f2', 'f1', 'f0']);
    expect(preloader.focused, 'f3');
    expect(loopLabel(player), '4/4');
  });

  testWidgets('plays at 250 ms a frame and dwells 1.5 s on the newest', (
    tester,
  ) async {
    final source = StaticLoopSource(window(0, 3));
    final player = playerFor(source)..first();
    addTearDown(player.dispose);
    await start(tester, player);
    expect(loopLabel(player), '1/4 · 1×');

    await wait(tester, 249);
    expect(player.index, 0);
    await wait(tester, 1);
    expect(player.index, 1);
    await wait(tester, 250);
    await wait(tester, 250);
    expect(player.index, 3);
    expect(preloader.focused, 'f3');
    await wait(tester, 1499);
    expect(player.index, 3, reason: 'still dwelling on the newest');
    await wait(tester, 1);
    expect(player.index, 0, reason: 'wrapped to the oldest');
    player.pause();
  });

  testWidgets('playing from the newest frame skips its dwell the first time', (
    tester,
  ) async {
    final player = playerFor(StaticLoopSource(window(0, 3)));
    addTearDown(player.dispose);
    expect(player.index, 3, reason: 'paused on the newest');
    await start(tester, player);
    await wait(tester, 249);
    expect(player.index, 3);
    await wait(tester, 1);
    expect(player.index, 0, reason: 'an ordinary frame, not the 1.5 s dwell');
    await wait(tester, 750);
    expect(player.index, 3);
    await wait(tester, 1499);
    expect(player.index, 3, reason: 'the next time round it dwells');
    await wait(tester, 1);
    expect(player.index, 0);

    // Paused on the end of a trimmed range, and at 2×.
    player.setTrimEnd(2);
    player.seek(2);
    player.faster();
    await start(tester, player);
    await wait(tester, 124);
    expect(player.index, 2);
    await wait(tester, 1);
    expect(player.index, 0);

    // Paused anywhere else, the frame plays its full time.
    player.seek(1);
    await start(tester, player);
    await wait(tester, 124);
    expect(player.index, 1);
    await wait(tester, 1);
    expect(player.index, 2);
    await wait(tester, 749);
    expect(player.index, 2, reason: "the range's end dwells");
    await wait(tester, 1);
    expect(player.index, 0);
    player.pause();
  });

  testWidgets('wakes once per frame step, never per display refresh', (
    tester,
  ) async {
    final player = playerFor(StaticLoopSource(window(0, 3)))..first();
    addTearDown(player.dispose);
    await start(tester, player);
    expect(
      tester.binding.hasScheduledFrame,
      isFalse,
      reason: 'no ticker asking for frames',
    );
    await wait(tester, 250);
    expect(player.index, 1);
    expect(tester.binding.hasScheduledFrame, isFalse);
    player.pause();
  });

  testWidgets('a speed change keeps the share of the frame already shown', (
    tester,
  ) async {
    final player = playerFor(StaticLoopSource(window(0, 3)))..first();
    addTearDown(player.dispose);
    await start(tester, player);
    await wait(tester, 750);
    expect(player.index, 3);
    await wait(tester, 750); // half of the newest frame's 1.5 s
    player.faster(); // 2×: the other half now takes 375 ms
    await wait(tester, 374);
    expect(player.index, 3);
    await wait(tester, 1);
    expect(player.index, 0);
    player.pause();
  });

  testWidgets('2× speed halves every delay', (tester) async {
    final player = playerFor(StaticLoopSource(window(0, 3)))..first();
    addTearDown(player.dispose);
    player.faster();
    expect(player.speed, 2);
    await start(tester, player);
    await wait(tester, 124);
    expect(player.index, 0);
    await wait(tester, 1);
    expect(player.index, 1);
    expect(loopLabel(player), '2/4 · 2×');
    for (var i = 0; i < 6; i++) {
      player.slower();
    }
    expect(player.speed, 0.25, reason: 'clamped to the slowest');
    player.pause();
  });

  testWidgets('holds on the current frame while the next one loads', (
    tester,
  ) async {
    final player = playerFor(StaticLoopSource(window(0, 3)));
    addTearDown(player.dispose);
    preloader.loading.add('f0');
    preloader.preloads.clear();
    await start(tester, player);
    await wait(tester, 1500);
    expect(player.index, 3, reason: 'never skips to a frame that is not ready');
    expect(player.buffering, isTrue);
    expect(loopLabel(player), 'buffering 4/4');
    expect(preloader.preloads, ['f0']);

    await wait(tester, 2000);
    expect(player.index, 3);
    preloader.finish('f0');
    await tester.pump(); // the load completing advances at once: no polling
    expect(player.index, 0);
    expect(player.buffering, isFalse);
    await wait(tester, 249);
    expect(player.index, 0, reason: 'the held time did not carry over');
    await wait(tester, 1);
    expect(player.index, 1);
    player.pause();
  });

  testWidgets('a loop larger than the cache keeps playing round', (
    tester,
  ) async {
    // Each frame counts 10: six of the ten fit.
    final loads = <String>[];
    final cache = SweepCache<String>(
      load: (path) async {
        loads.add(path);
        await Future<void>.delayed(const Duration(milliseconds: 40));
        return path;
      },
      sizeOf: (_) => 10,
      release: (_) {},
      budgetBytes: 60,
    );
    addTearDown(cache.dispose);
    final source = StaticLoopSource(window(0, 9));
    final player = RadarLoopPlayer(
      source: source,
      preloader: cache,
      durations: testDurations,
    );
    addTearDown(player.dispose);
    for (var i = 0; i < 20; i++) {
      await wait(tester, 50);
    }
    expect(cache.length, 6);
    expect(player.index, 9);
    expect(player.frameState(0), FrameLoadState.loading, reason: 'let go');

    loads.clear();
    player.play();
    final shown = <int>[];
    var held = 0;
    for (var ms = 0; ms < 15000; ms += 10) {
      await wait(tester, 10);
      if (shown.isEmpty || shown.last != player.index) shown.add(player.index);
      if (player.buffering) held++;
      expect(cache.length, lessThanOrEqualTo(6));
    }
    // Several times round, every frame in turn.
    expect(shown.length, greaterThan(25));
    for (var i = 1; i < shown.length; i++) {
      expect(shown[i], (shown[i - 1] + 1) % 10);
    }
    expect(held, lessThan(10), reason: 'frames are read ahead');
    player.pause();
    await wait(tester, 500);
  });

  testWidgets('playback holds for a frame with room for only two', (
    tester,
  ) async {
    final cache = SweepCache<String>(
      load: (path) async => path,
      sizeOf: (_) => 10,
      release: (_) {},
      budgetBytes: 20,
    );
    addTearDown(cache.dispose);
    final source = StaticLoopSource(window(0, 5));
    final player = RadarLoopPlayer(
      source: source,
      preloader: cache,
      durations: testDurations,
    );
    addTearDown(player.dispose);
    player
      ..setTrimStart(1)
      ..setTrimEnd(4)
      ..play();
    final shown = <int>{};
    var steps = 0;
    for (var ms = 0, last = -1; ms < 8000; ms += 50) {
      await wait(tester, 50);
      if (player.index != last) steps++;
      shown.add(last = player.index);
    }
    expect(shown.containsAll({1, 2, 3, 4}), isTrue);
    expect(steps, greaterThan(8), reason: 'the loop never sticks');
    player.pause();
    await wait(tester, 500);
  });

  testWidgets('skips a frame that fails to load', (tester) async {
    preloader.broken.add('f2');
    final player = playerFor(StaticLoopSource(window(0, 4)));
    addTearDown(player.dispose);
    await tester.pump(); // the preloads settle; f2's fails
    expect(player.frameState(2), FrameLoadState.failed);
    player.seek(0);
    await start(tester, player);
    await wait(tester, 250);
    expect(player.index, 1);
    await wait(tester, 250);
    expect(player.index, 3, reason: 'past the broken frame, on schedule');
    expect(player.buffering, isFalse);
    player.pause();
  });

  testWidgets('a frame that fails while the player holds for it is skipped', (
    tester,
  ) async {
    final player = playerFor(StaticLoopSource(window(0, 3)));
    addTearDown(player.dispose);
    preloader.loading.add('f2');
    player.seek(1);
    await start(tester, player);
    await wait(tester, 250);
    expect(player.buffering, isTrue);
    // The load fails: the next preload of it errors too.
    preloader.loading.remove('f2');
    preloader.broken.add('f2');
    preloader._pending.remove('f2')?.completeError(StateError('truncated'));
    await tester.pump();
    expect(player.index, 3);
    expect(player.buffering, isFalse);
    player.pause();
  });

  testWidgets('with every other frame broken, playback stays put', (
    tester,
  ) async {
    preloader.broken.addAll(['f0', 'f1']);
    final player = playerFor(StaticLoopSource(window(0, 2)));
    addTearDown(player.dispose);
    await tester.pump();
    await start(tester, player);
    await wait(tester, 5000);
    expect(player.index, 2);
    expect(player.buffering, isFalse);
    player.pause();
  });

  testWidgets('arrow keys step and pause; Space, Home and End', (tester) async {
    final source = StaticLoopSource(window(0, 3));
    final player = playerFor(source);
    addTearDown(player.dispose);
    await tester.pumpWidget(
      RadarLoopShortcuts(
        player: player,
        child: const Focus(autofocus: true, child: SizedBox()),
      ),
    );
    await tester.sendKeyEvent(LogicalKeyboardKey.space);
    await tester.pump();
    expect(player.playing, isTrue);
    await wait(tester, 250);
    expect(player.index, 0);

    await tester.sendKeyEvent(LogicalKeyboardKey.arrowRight);
    expect((player.playing, player.index), (false, 1));
    await tester.sendKeyEvent(LogicalKeyboardKey.arrowLeft);
    await tester.sendKeyEvent(LogicalKeyboardKey.arrowLeft);
    expect(player.index, 0, reason: 'stops at the oldest');
    await tester.sendKeyEvent(LogicalKeyboardKey.end);
    expect(player.index, 3);
    await tester.sendKeyEvent(LogicalKeyboardKey.home);
    expect(player.index, 0);

    await tester.sendKeyEvent(LogicalKeyboardKey.equal);
    expect(player.speed, 2);
    await tester.sendKeyEvent(LogicalKeyboardKey.minus);
    await tester.sendKeyEvent(LogicalKeyboardKey.minus);
    expect(player.speed, 0.5);
  });

  testWidgets('[ and ] change the frame count, within 2–60', (tester) async {
    final source = StaticLoopSource(window(0, 9), frameCount: 4);
    final player = playerFor(source);
    addTearDown(player.dispose);
    await tester.pumpWidget(
      RadarLoopShortcuts(
        player: player,
        child: const Focus(autofocus: true, child: SizedBox()),
      ),
    );
    expect(player.frames.map((f) => f.path), ['f6', 'f7', 'f8', 'f9']);
    await tester.sendKeyEvent(LogicalKeyboardKey.bracketRight);
    expect(player.frameCount, 5);
    expect(player.frames.first.path, 'f5', reason: 'an older scan joins');
    expect(preloader.windows.last.first, 'f5');
    for (var i = 0; i < 10; i++) {
      await tester.sendKeyEvent(LogicalKeyboardKey.bracketLeft);
    }
    expect(player.frameCount, RadarLoopPlayer.minFrameCount);
    expect(player.frames.map((f) => f.path), ['f8', 'f9']);
    player.setFrameCount(500);
    expect(player.frameCount, RadarLoopPlayer.maxFrameCount);
    expect(player.length, 10, reason: 'all the directory has');
  });

  group('live source', () {
    late StreamController<LiveUpdate> updates;
    late LiveRadarController controller;
    late List<int> requested;

    setUp(() {
      updates = StreamController<LiveUpdate>();
      requested = [];
      controller = LiveRadarController(
        updates.stream,
        onFrameCount: requested.add,
      );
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

    testWidgets('a new scan joins the loop without moving playback', (
      tester,
    ) async {
      await send(tester, window(0, 3));
      final player = playerFor(controller);
      addTearDown(player.dispose);
      await start(tester, player);
      await wait(tester, 250);
      await wait(tester, 250);
      expect(controller.selectedPath, 'f1');

      // f4 arrives and f0 drops out: playback stays on f1 (now index 0),
      // although the controller was following the newest frame.
      await send(tester, window(1, 4));
      expect(player.playing, isTrue);
      expect(controller.selectedPath, 'f1');
      expect(preloader.preloads.sublist(4), ['f4', 'f3', 'f2', 'f1']);
      await wait(tester, 250);
      expect(controller.selectedPath, 'f2');

      // The frame on screen drops out: playback moves on to the next one.
      await send(tester, window(3, 6));
      expect(controller.selectedPath, 'f3');

      // Stopped: the controller's follow-latest rule is back in charge.
      player.last();
      await send(tester, window(4, 7));
      expect(controller.selectedPath, 'f7');
    });

    testWidgets('frame count goes to the live watch', (tester) async {
      await send(tester, window(0, 3));
      final player = playerFor(controller);
      addTearDown(player.dispose);
      player.setFrameCount(13);
      player.setFrameCount(1);
      expect(requested, [13, 2]);
      expect(controller.frameCount, 2);
    });
  });

  test('speed labels', () {
    expect(RadarLoopPlayer.speeds.map(speedLabel), [
      '0.25×',
      '0.5×',
      '1×',
      '2×',
      '4×',
    ]);
  });
}
