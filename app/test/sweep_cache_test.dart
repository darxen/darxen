import 'dart:async';

import 'package:darxen/widgets/sweep_cache.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';

/// A stand-in GPU resource.
class Res {
  Res(this.path);
  final String path;
}

void main() {
  late Map<String, Completer<Res>> pending;
  late List<String> loads;
  late List<String> released;

  SweepCache<Res> cache({int budget = 1 << 30}) => SweepCache<Res>(
    load: (path) {
      loads.add(path);
      return (pending[path] = Completer<Res>()).future;
    },
    sizeOf: (_) => 10,
    release: (r) => released.add(r.path),
    budgetBytes: budget,
  );

  /// Finishes the load of [path] and lets the cache store it.
  Future<void> finish(String path) async {
    // A preload starts once its caller is done asking.
    await Future<void>.delayed(Duration.zero);
    pending[path]!.complete(Res(path));
    await Future<void>.delayed(Duration.zero);
  }

  setUp(() {
    pending = {};
    loads = [];
    released = [];
  });

  test('obtain loads each path once, however many ask', () async {
    final c = cache();
    final first = c.obtain('a');
    final second = c.obtain('a');
    expect(loads, ['a']);
    expect(c.isReady('a'), isFalse);
    await finish('a');
    expect(identical(await first, await second), isTrue);
    expect(c.isReady('a'), isTrue);
    expect(c.ready('a'), same(await first));
    await c.obtain('a');
    expect(loads, ['a'], reason: 'ready: no reload');
  });

  test('a failed load can be retried', () async {
    final c = cache();
    final failing = c.obtain('a');
    pending['a']!.completeError(StateError('bad file'));
    await expectLater(failing, throwsStateError);
    unawaited(c.obtain('a'));
    expect(loads, ['a', 'a']);
  });

  test(
    'retainOnly releases frames outside the window, but not the shown one',
    () async {
      final c = cache();
      for (final p in ['a', 'b', 'c']) {
        unawaited(c.obtain(p));
        await finish(p);
      }
      c.shown = 'a';
      c.retainOnly(['b', 'c', 'd']);
      expect(released, isEmpty, reason: 'a is on screen');
      expect(c.paths.toSet(), {'a', 'b', 'c'});

      c.shown = 'b';
      expect(released, ['a'], reason: 'released once no longer shown');
      c.retainOnly(['c']);
      expect(released, ['a'], reason: 'b is still shown');
      c.shown = 'c';
      expect(released, ['a', 'b']);
    },
  );

  test('the budget evicts the frames farthest from the focus first', () async {
    final c = cache(budget: 30);
    final window = ['a', 'b', 'c', 'd', 'e'];
    c.retainOnly(window);
    c.focus = 'd';
    // Preloaded newest first, as the player does.
    for (final p in window.reversed) {
      unawaited(c.preload(p));
      await finish(p);
    }
    // e, d, c fill the budget; b (2 from d) and then a (3) are the farthest.
    expect(released, ['b', 'a']);
    expect(c.paths.toSet(), {'c', 'd', 'e'});
    expect(c.bytes, 30);
  });

  test(
    'warm frames outlive their window, and go first under the budget',
    () async {
      final c = cache(budget: 40);
      c.retainOnly(['q0', 'q1']);
      for (final p in ['q1', 'q0']) {
        unawaited(c.preload(p));
        await finish(p);
      }
      c.shown = 'q1';
      // A product switch: q stays warm while u becomes the window.
      c.setWarm({'q0', 'q1'}, release: false);
      c.retainOnly(['u0', 'u1']);
      c.focus = 'u1';
      c.shown = 'u1';
      expect(released, isEmpty, reason: 'the shown q1 is warm too');
      for (final p in ['u1', 'u0']) {
        unawaited(c.preload(p));
        await finish(p);
      }
      expect(c.paths.toSet(), {'q0', 'q1', 'u0', 'u1'});

      // Over budget: a warm frame goes before any window frame.
      unawaited(c.preload('u2'));
      c.retainOnly(['u0', 'u1', 'u2']);
      await finish('u2');
      expect(released.single, startsWith('q'));

      // The warm product stops: its frames go.
      c.warm = const {};
      expect(c.paths.toSet(), {'u0', 'u1', 'u2'});
    },
  );

  test('sixty HD frames fit on the desktop', () {
    const hdFrame = 720 * 1840 * 4 + SweepCache.overheadBytes;
    int fits(TargetPlatform p) => SweepCache.defaultBudgetBytes(p) ~/ hdFrame;
    expect(fits(TargetPlatform.linux), greaterThanOrEqualTo(60));
    expect(fits(TargetPlatform.android), 50);
  });

  test('while playing, the frames that come up last go first', () async {
    final c = cache(budget: 30);
    c.retainOnly(['a', 'b', 'c', 'd', 'e']);
    for (final p in ['e', 'd', 'c']) {
      unawaited(c.preload(p));
      await finish(p);
    }
    c
      ..focus = 'e'
      ..playing = true;
    // The loop comes round to a: d was just shown, so it is the last back.
    unawaited(c.preload('a'));
    await finish('a');
    expect(c.isReady('a'), isTrue);
    expect(released, ['d']);
  });

  test('frames outside the priority set are evicted first', () async {
    final c = cache(budget: 30);
    final window = ['a', 'b', 'c', 'd', 'e'];
    c.retainOnly(window);
    c.focus = 'e';
    c.priority = {'a', 'b'}; // a trimmed range far from the focus
    for (final p in ['e', 'a', 'b', 'd', 'c']) {
      unawaited(c.preload(p));
      await finish(p);
    }
    // d and c are nearer the focus than a and b, but outside the range.
    expect(released, ['d', 'c']);
    expect(c.paths.toSet(), {'a', 'b', 'e'});
  });

  test('a frame obtained for drawing survives its own arrival', () async {
    final c = cache(budget: 20);
    c.retainOnly(['a', 'b', 'c']);
    c.focus = 'c';
    for (final p in ['c', 'b']) {
      unawaited(c.preload(p));
      await finish(p);
    }
    final drawn = c.obtain('a');
    await finish('a');
    expect(c.ready('a'), same(await drawn));
    expect(released, [
      'b',
    ], reason: 'the farthest unprotected frame went instead');
  });

  test('preloads load the focused frame alone, then a few at a time', () async {
    final c = cache();
    final window = ['a', 'b', 'c', 'd', 'e', 'f'];
    c.retainOnly(window);
    for (final p in window.reversed) {
      unawaited(c.preload(p));
    }
    c.focus = 'c'; // set after, as the player does
    expect(loads, isEmpty);
    await Future<void>.delayed(Duration.zero);
    expect(loads, ['c']);
    await finish('c');
    expect(loads, ['c', 'f', 'e', 'd'], reason: 'three at once');
    await finish('e');
    expect(loads, ['c', 'f', 'e', 'd', 'b']);

    // A failure makes room too.
    pending['f']!.completeError(StateError('bad file'));
    await Future<void>.delayed(Duration.zero);
    expect(loads.last, 'a');
  });

  test('a queued preload starts at once when a view needs it', () async {
    final c = cache();
    c.retainOnly(['a', 'b', 'c']);
    c.focus = 'c';
    final preload = c.preload('a');
    unawaited(c.preload('c'));
    await Future<void>.delayed(Duration.zero);
    expect(loads, ['c']);
    final drawn = c.obtain('a');
    expect(loads, ['c', 'a']);
    await finish('a');
    await preload;
    expect(c.ready('a'), same(await drawn));
    expect(loads, ['c', 'a'], reason: 'loaded once for both');
  });

  test('queued preloads that leave the window are never loaded', () async {
    final c = cache();
    c.retainOnly(['a', 'b']);
    c.focus = 'b';
    unawaited(c.preload('b'));
    final left = c.preload('a');
    await Future<void>.delayed(Duration.zero);
    c.retainOnly(['b', 'c']);
    await expectLater(left, throwsStateError);
    await finish('b');
    expect(loads, ['b']);
  });

  test('eviction never takes the shown or focused frame', () async {
    final c = cache(budget: 10);
    c.retainOnly(['a', 'b', 'c']);
    c.focus = 'c';
    c.shown = 'a';
    for (final p in ['a', 'c', 'b']) {
      unawaited(c.obtain(p));
      await finish(p);
    }
    // Over budget, but a (shown), c (focus) and b (just loaded) are all kept.
    expect(c.paths.toSet(), {'a', 'b', 'c'});
    c.focus = 'b';
    c.retainOnly(['a', 'b', 'c']);
    expect(released, ['c'], reason: 'the only frame left unprotected');
  });

  test('dispose releases everything, and late loads on arrival', () async {
    final c = cache();
    unawaited(c.obtain('a'));
    await finish('a');
    final late = c.obtain('b');
    c.dispose();
    expect(released, ['a']);
    pending['b']!.complete(Res('b'));
    await expectLater(late, throwsStateError);
    expect(released, ['a', 'b']);
    await expectLater(c.obtain('c'), throwsStateError);
  });
}
