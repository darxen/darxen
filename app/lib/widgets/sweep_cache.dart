import 'dart:async';

import 'package:flutter/foundation.dart';

import 'radar_view.dart';

/// What a loop player needs from a cache of decoded frames.
abstract interface class FramePreloader {
  /// Whether [path] can be shown without waiting.
  bool isReady(String path);

  /// Starts loading [path] (no-op if ready or already loading). Completes
  /// when it is ready; failures complete with an error.
  Future<void> preload(String path);

  /// The loop's frames, oldest first: everything else may be released.
  void retainOnly(List<String> window);

  /// The frame being shown or about to be; eviction starts farthest from it.
  set focus(String? path);

  /// Frames to keep longest (a loop's trim range): others are evicted first.
  set priority(Set<String> paths);

  /// Whether the window is playing as a loop: the frame shown after its last
  /// is its first, so eviction starts with the one longest from coming up.
  set playing(bool playing);
}

/// The GPU sweeps of one viewport's frames, keyed by file path.
///
/// * [obtain] loads a frame once, however many callers ask at the same time.
/// * [preload]s wait their turn: the focused frame alone first (what the
///   user is waiting for gets the whole machine), then the window's, in the
///   order asked, at most [maxParallelLoads] at a time.
/// * [ready] looks one up synchronously, so a preloaded frame can be swapped
///   in within the same frame.
/// * [retainOnly] releases frames that left the loop.
/// * A byte budget evicts the frames farthest (in loop order) from [focus]
///   first, or while [playing], the ones that come up last, never the next;
///   they reload on demand.
///
/// The frame on screen ([shown]) and [focus] are never released, so a
/// [RadarView] can keep drawing its sweep while the window changes. Generic
/// over the resource so tests can run without a GPU; [SweepCache.gpu] is the
/// real one.
class SweepCache<T extends Object> implements FramePreloader {
  SweepCache({
    required this.load,
    required this.sizeOf,
    required this.release,
    int? budgetBytes,
  }) : budgetBytes = budgetBytes ?? defaultBudgetBytes();

  /// 60 super-resolution frames (720 × 1840 RGBA texels each) use 303 MiB,
  /// and fit. A phone, with less memory, keeps 48 of them, and a longer loop
  /// reloads the rest as it plays.
  static int defaultBudgetBytes([TargetPlatform? platform]) =>
      switch (platform ?? defaultTargetPlatform) {
        TargetPlatform.android || TargetPlatform.iOS when !kIsWeb => 256 << 20,
        _ => 320 << 20,
      };

  /// Loads in flight at once, beyond which preloads wait. Twelve at once
  /// each took four times as long to decode, and ten times to upload.
  static const maxParallelLoads = 3;

  /// Bytes counted per sweep beyond its texture: the palette and shader.
  static const overheadBytes = 2048;

  /// Decodes files with Rust and uploads them as [RadarSweepResource]s.
  static SweepCache<RadarSweepResource> gpu({int? budgetBytes}) =>
      SweepCache<RadarSweepResource>(
        load: RadarSweepResource.load,
        sizeOf: (sweep) => sweep.textureBytes + overheadBytes,
        release: (sweep) => sweep.dispose(),
        budgetBytes: budgetBytes,
      );

  /// Loads one frame.
  final Future<T> Function(String path) load;

  /// Bytes [resource] counts against [budgetBytes].
  final int Function(T resource) sizeOf;

  /// Frees [resource]; called exactly once per loaded resource.
  final void Function(T resource) release;
  final int budgetBytes;

  final _ready = <String, T>{};
  final _loading = <String, Future<T>>{};

  /// Preloads not started yet, in the order asked.
  final _queued = <String, Completer<T>>{};
  List<String> _window = const [];
  String? _focus;
  String? _shown;
  Set<String> _priority = const {};
  Set<String> _warm = const {};
  bool _playing = false;
  bool _disposed = false;

  /// Frames loaded and held.
  int get length => _ready.length;

  /// Bytes held, as counted against [budgetBytes].
  int get bytes => _ready.values.fold(0, (sum, r) => sum + sizeOf(r));

  /// Paths held, in no particular order.
  Iterable<String> get paths => _ready.keys;

  /// The resource for [path] if it is loaded.
  T? ready(String path) => _ready[path];

  @override
  bool isReady(String path) => _ready.containsKey(path);

  /// The resource for [path], loading it if needed. A frame loaded for
  /// [obtain] is not evicted by its own arrival (its caller is about to draw
  /// it); one loaded for [preload] competes for the budget like the rest.
  Future<T> obtain(String path) {
    if (_disposed) return Future.error(StateError('SweepCache is disposed'));
    final ready = _ready[path];
    if (ready != null) return Future.value(ready);
    final queued = _queued.remove(path);
    final loading = _loading[path] ?? _start(path, protect: true);
    queued?.complete(loading);
    return loading;
  }

  Future<T> _start(String path, {required bool protect}) {
    return _loading[path] = load(path).then(
      (resource) {
        _loading.remove(path);
        _pump();
        if (_disposed) {
          release(resource);
          throw StateError('SweepCache is disposed');
        }
        _ready[path] = resource;
        _enforceBudget(keep: protect ? path : null);
        return resource;
      },
      onError: (Object error, StackTrace stack) {
        _loading.remove(path);
        _pump();
        Error.throwWithStackTrace(error, stack);
      },
    );
  }

  @override
  Future<void> preload(String path) {
    if (_disposed) return Future.error(StateError('SweepCache is disposed'));
    final ready = _ready[path];
    if (ready != null) return Future.value();
    final loading = _loading[path] ?? _queued[path]?.future;
    if (loading != null) return loading;
    final queued = _queued[path] = Completer<T>();
    queued.future.ignore(); // the caller may not be listening
    // Once the caller has asked for the rest of its window and set [focus].
    scheduleMicrotask(_pump);
    return queued.future;
  }

  /// Starts queued preloads while there is room.
  void _pump() {
    while (!_disposed &&
        _queued.isNotEmpty &&
        _loading.length < maxParallelLoads &&
        !_loading.containsKey(_focus)) {
      final path = _queued.containsKey(_focus)
          ? _focus!
          : _queued.keys.firstWhere(
              _window.contains,
              orElse: () => _queued.keys.first,
            );
      _queued.remove(path)!.complete(_start(path, protect: false));
    }
  }

  @override
  void retainOnly(List<String> window) {
    _window = List.unmodifiable(window);
    final keep = {...window, ..._warm, ?_shown, ?_focus};
    for (final path in _ready.keys.where((p) => !keep.contains(p)).toList()) {
      release(_ready.remove(path)!);
    }
    for (final path in _queued.keys.where((p) => !keep.contains(p)).toList()) {
      _queued.remove(path)!.completeError(StateError('$path left the loop'));
    }
    _enforceBudget();
  }

  @override
  set focus(String? path) {
    _focus = path;
  }

  String? get focus => _focus;

  /// Frames of a product that may come back soon (the previous one, still
  /// watched): kept when they leave the window, but evicted before any
  /// window frame. An empty set releases them.
  set warm(Set<String> paths) => setWarm(paths);

  /// Sets [warm]. With `release: false` nothing is released until the next
  /// [retainOnly]: for a source switch, where the new window is not known
  /// yet and the frames on their way out of [warm] may be the new window.
  void setWarm(Set<String> paths, {bool release = true}) {
    _warm = Set.unmodifiable(paths);
    if (release) retainOnly(_window);
  }

  Set<String> get warm => _warm;

  @override
  set priority(Set<String> paths) {
    _priority = Set.unmodifiable(paths);
  }

  @override
  set playing(bool playing) {
    _playing = playing;
  }

  /// The frame a view is drawing: never released while shown. A previously
  /// shown frame that is no longer in the window is released.
  set shown(String? path) {
    final previous = _shown;
    _shown = path;
    if (previous != null &&
        previous != path &&
        previous != _focus &&
        !_warm.contains(previous) &&
        _window.isNotEmpty &&
        !_window.contains(previous)) {
      final resource = _ready.remove(previous);
      if (resource != null) release(resource);
    }
  }

  String? get shown => _shown;

  /// Releases the frames farthest from [focus] until under budget, never the
  /// shown or focused frame, nor [keep] (just obtained by a caller), nor
  /// while playing the next one: the player may be holding for it.
  void _enforceBudget({String? keep}) {
    var total = bytes;
    if (total <= budgetBytes) return;
    final focusIndex = switch (_focus) {
      final focus? when _window.contains(focus) => _window.indexOf(focus),
      _ => _window.length - 1,
    };
    int distance(String path) {
      final i = _window.indexOf(path);
      if (i < 0) return 1 << 30;
      return _playing
          ? (i - focusIndex) % _window.length
          : (i - focusIndex).abs();
    }

    // Outside the priority set first, then farthest from the focus first.
    int rank(String path) =>
        (_priority.contains(path) ? 0 : 1 << 31) + distance(path);
    final next = _playing ? _nextUp(focusIndex) : null;
    final candidates =
        _ready.keys
            .where((p) => p != _shown && p != _focus && p != keep && p != next)
            .toList()
          ..sort((a, b) => rank(b).compareTo(rank(a)));
    for (final path in candidates) {
      if (total <= budgetBytes) break;
      final resource = _ready.remove(path)!;
      total -= sizeOf(resource);
      release(resource);
    }
  }

  /// The frame playback shows after the one at [index]: the next in the
  /// window that is in [priority] (when set), around the end.
  String? _nextUp(int index) {
    for (var n = 1; n < _window.length; n++) {
      final path = _window[(index + n) % _window.length];
      if (_priority.isEmpty || _priority.contains(path)) return path;
    }
    return null;
  }

  /// Releases everything; loads still in flight are released on arrival.
  void dispose() {
    _disposed = true;
    for (final queued in _queued.values) {
      queued.completeError(StateError('SweepCache is disposed'));
    }
    _queued.clear();
    for (final resource in _ready.values) {
      release(resource);
    }
    _ready.clear();
  }
}
