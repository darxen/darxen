import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge.dart' show Int64List;

import '../src/clock.dart';
import '../src/rust/api/animation.dart';
import '../src/rust/api/annotation.dart';
import '../src/rust/api/live.dart';
import '../src/rust/api/radar.dart' show RadarFrame;
import 'loop_control_bar.dart';
import 'radar_info_overlay.dart';
import 'radar_view.dart';
import 'sweep_cache.dart';

/// A window of frames, oldest first, with one selected: a live source
/// (`LiveRadarController`) or a directory ([StaticLoopSource]).
///
/// Sources keep the follow-latest rule: selecting the newest frame follows
/// new frames as they arrive; selecting an older one pins it.
abstract interface class LoopSource implements Listenable {
  List<LiveFrameInfo> get frames;
  int get selectedIndex;
  void select(int index);

  /// Frames wanted in the window (live sources backfill up to it).
  int get frameCount;
  void setFrameCount(int count);

  /// The largest [frameCount] worth asking for.
  int get maxFrameCount;

  /// Whether new frames arrive on their own (a live server source).
  bool get isLive;
}

/// The newest [frameCount] of a fixed list of frames (a directory).
class StaticLoopSource extends ChangeNotifier implements LoopSource {
  StaticLoopSource(List<LiveFrameInfo> all, {this._frameCount = 12})
    : _all = List.unmodifiable(all) {
    _slice();
    _selectedIndex = _frames.isEmpty ? 0 : _frames.length - 1;
  }

  final List<LiveFrameInfo> _all;
  int _frameCount;
  List<LiveFrameInfo> _frames = const [];
  int _selectedIndex = 0;

  /// Every frame available, oldest first.
  List<LiveFrameInfo> get all => _all;

  @override
  List<LiveFrameInfo> get frames => _frames;

  @override
  int get selectedIndex => _selectedIndex;

  @override
  int get frameCount => _frameCount;

  @override
  int get maxFrameCount => _all.length;

  @override
  bool get isLive => false;

  @override
  void select(int index) {
    if (_frames.isEmpty) return;
    _selectedIndex = index.clamp(0, _frames.length - 1);
    notifyListeners();
  }

  @override
  void setFrameCount(int count) {
    final pinned = _frames.isEmpty ? null : _frames[_selectedIndex].path;
    final following = _selectedIndex == _frames.length - 1;
    _frameCount = count;
    _slice();
    final kept = _frames.indexWhere((f) => f.path == pinned);
    _selectedIndex = following || _frames.isEmpty
        ? (_frames.length - 1).clamp(0, 1 << 30)
        : (kept < 0 ? 0 : kept);
    notifyListeners();
  }

  void _slice() {
    final start = (_all.length - _frameCount).clamp(0, _all.length);
    _frames = List.unmodifiable(_all.sublist(start));
  }
}

/// Display time per frame for scan times (Unix seconds), oldest first.
typedef FrameDurations = List<Duration> Function(List<int> scanTimes);

/// The shared schedule (`darxen_core::animation::UniformTiming`): 250 ms a
/// frame, 1.5 s on the newest, the same delays `darxen-render` writes to GIFs.
List<Duration> uniformFrameDurations(List<int> scanTimes) => [
  for (final ms in uniformFrameDurationsMs(
    scanTimes: Int64List.fromList(scanTimes),
    frameMs: 250,
    lastDwellMs: 1500,
  ))
    Duration(milliseconds: ms),
];

/// Plays a [LoopSource]'s window as a loop.
///
/// * **Preloading**: whenever the window changes, frames outside it are
///   released and every frame in it is loaded, newest first.
/// * **Playback**: a timer fires when the current frame's duration (from
///   [durations], divided by [speed]) has passed, so a 4 Hz loop wakes the
///   app 4 times a second rather than on every display refresh. If the next frame is not
///   loaded yet, playback holds on the current one ([buffering]) instead of
///   skipping. After the newest frame's dwell it wraps to the oldest.
/// * **Live sources**: while playing, the player keeps its place when frames
///   arrive or drop out (a new scan just joins the loop); while stopped, the
///   source's own follow-latest and pinning rules apply.
/// * **Trim**: [trimStart] and [trimEnd] pin the played range to frames by
///   path, so they stay put as live frames shift the indices; `null` is open
///   (the oldest / newest frame, following new arrivals). Playback wraps
///   within the range and dwells on its last frame; stepping and selecting
///   may still visit any frame. A pinned frame that leaves the window opens
///   its end of the range. Range frames preload first and are evicted last.
class RadarLoopPlayer extends ChangeNotifier {
  RadarLoopPlayer({
    required this.source,
    required this.preloader,
    this.durations = uniformFrameDurations,
  }) {
    source.addListener(_onSource);
    _onSource();
  }

  static const speeds = [0.25, 0.5, 1.0, 2.0, 4.0];
  static const minFrameCount = 2;
  static const maxFrameCount = 60;

  /// Frames loaded ahead while playing, when the loop is larger than the
  /// preloader holds.
  static const readAhead = 4;

  final LoopSource source;
  final FramePreloader preloader;
  final FrameDurations durations;

  /// Fires when the current frame's time is up: one wake-up per frame
  /// step, not one per display refresh.
  Timer? _timer;

  /// When the current frame went up (shifted on speed changes so the same
  /// fraction of it has passed).
  DateTime _frameStart = DateTime.fromMillisecondsSinceEpoch(0);

  List<LiveFrameInfo> _window = const [];
  List<Duration> _durations = const [];
  String? _currentPath;
  int _currentScan = 0;
  bool _selecting = false;
  bool _playing = false;
  bool _buffering = false;
  int _speedIndex = speeds.indexOf(1.0);
  String? _trimStart;
  String? _trimEnd;
  List<Duration> _rangeDurations = const [];
  final _failed = <String>{};

  /// Frames asked of [preloader] that have neither come nor failed.
  final _asked = <String>{};

  List<LiveFrameInfo> get frames => source.frames;
  int get length => source.frames.length;
  int get index => source.selectedIndex;
  bool get playing => _playing;

  /// Holding because the next frame is still loading.
  bool get buffering => _buffering;
  double get speed => speeds[_speedIndex];
  int get frameCount => source.frameCount;

  /// The current frame's display time at [speed]: inside the range, the
  /// range's own schedule (its last frame dwells); outside, the window's.
  Duration get currentDuration {
    final i = index;
    final start = rangeStartIndex;
    final base = i >= start && i - start < _rangeDurations.length
        ? _rangeDurations[i - start]
        : (i < _durations.length ? _durations[i] : Duration.zero);
    return base * (1 / speed);
  }

  /// First frame of the trim range, by path; `null` is open (the oldest).
  String? get trimStart => _trimStart;

  /// Last frame of the trim range, by path; `null` is open (the newest).
  String? get trimEnd => _trimEnd;

  bool get isTrimmed => _trimStart != null || _trimEnd != null;

  /// Index of the range's first frame.
  int get rangeStartIndex {
    final start = _trimStart;
    return start == null
        ? 0
        : frames.indexWhere((f) => f.path == start).clamp(0, length);
  }

  /// Index of the range's last frame (−1 with no frames).
  int get rangeEndIndex {
    final end = _trimEnd;
    return end == null ? length - 1 : frames.indexWhere((f) => f.path == end);
  }

  /// Whether frame [i] is ready to show, still loading, or failed to load.
  FrameLoadState frameState(int i) {
    final path = frames[i].path;
    if (preloader.isReady(path)) return FrameLoadState.ready;
    return _failed.contains(path)
        ? FrameLoadState.failed
        : FrameLoadState.loading;
  }

  /// Starts the range at frame [i]; the oldest frame (or `null`) opens it.
  /// An end before it is pushed along.
  void setTrimStart(int? i) {
    if (length == 0) return;
    final start = i?.clamp(0, length - 1);
    _trimStart = start == null || start == 0 ? null : frames[start].path;
    if (start != null && start > rangeEndIndex) {
      _trimEnd = start == length - 1 ? null : frames[start].path;
    }
    _onRangeChanged();
  }

  /// Ends the range at frame [i]; the newest frame (or `null`) opens it.
  /// A start after it is pushed along.
  void setTrimEnd(int? i) {
    if (length == 0) return;
    final end = i?.clamp(0, length - 1);
    _trimEnd = end == null || end == length - 1 ? null : frames[end].path;
    if (end != null && end < rangeStartIndex) {
      _trimStart = end == 0 ? null : frames[end].path;
    }
    _onRangeChanged();
  }

  /// `I`: the range starts at the current frame.
  void markIn() => setTrimStart(index);

  /// `O`: the range ends at the current frame.
  void markOut() => setTrimEnd(index);

  /// `X`: plays the whole window again.
  void clearTrim() {
    _trimStart = null;
    _trimEnd = null;
    _onRangeChanged();
  }

  /// Back to live: stops, opens the range's end and shows the newest frame,
  /// which follows new scans again.
  void goLive() {
    pause();
    _trimEnd = null;
    _onRangeChanged();
    last();
  }

  void _onRangeChanged() {
    _updateRange();
    _schedule();
    notifyListeners();
  }

  /// Recomputes the range schedule and tells the preloader what to favour,
  /// loading range frames first.
  void _updateRange() {
    final frames = this.frames;
    if (frames.isEmpty) {
      _rangeDurations = const [];
      preloader.priority = const {};
      return;
    }
    final range = frames.sublist(rangeStartIndex, rangeEndIndex + 1);
    _rangeDurations = durations([
      for (final f in range) f.scanTimeEpoch.toInt(),
    ]);
    preloader.priority = {for (final f in range) f.path};
  }

  void _preload(String path) {
    _asked.add(path);
    unawaited(
      preloader
          .preload(path)
          .then(
            (_) {
              _asked.remove(path);
              // A switch to another source may have retired this player.
              if (_disposed) return;
              _failed.remove(path);
              // Holding for this frame: it is here, go on at once.
              if (_playing && _buffering && preloader.isReady(path)) _advance();
              notifyListeners();
            },
            onError: (Object _) {
              _asked.remove(path);
              if (_disposed) return;
              _failed.add(path);
              // Holding for this frame: it will not come, go on past it.
              if (_playing && _buffering) {
                _buffering = false;
                _advance();
              }
              notifyListeners();
            },
          ),
    );
  }

  void play() {
    if (_playing || length < 2) return;
    if (index < rangeStartIndex || index > rangeEndIndex) {
      _select(rangeStartIndex);
    }
    _playing = true;
    preloader.playing = true;
    _frameStart = clock.now().subtract(_resumeCredit());
    _schedule();
    _preloadAhead();
    notifyListeners();
  }

  /// Playing from the range's last frame (paused there, typically on the
  /// newest scan): its dwell has already been seen, so the loop moves on
  /// after an ordinary frame's time, the one before it, not the full dwell.
  Duration _resumeCredit() {
    final n = _rangeDurations.length;
    if (n < 2 || index != rangeEndIndex) return Duration.zero;
    final extra = _rangeDurations[n - 1] - _rangeDurations[n - 2];
    return extra.isNegative ? Duration.zero : extra * (1 / speed);
  }

  void pause() {
    if (!_playing) return;
    _playing = false;
    preloader.playing = false;
    _buffering = false;
    _timer?.cancel();
    _timer = null;
    notifyListeners();
  }

  void togglePlay() => _playing ? pause() : play();

  /// Pauses and moves [delta] frames, stopping at either end.
  void step(int delta) {
    pause();
    if (length > 0) _select((index + delta).clamp(0, length - 1));
  }

  /// Pauses on frame [i] (scrubbing), inside the trim range or not.
  void seek(int i) {
    pause();
    if (length > 0) _select(i.clamp(0, length - 1));
  }

  /// Pauses on the oldest frame.
  void first() => step(-length);

  /// Pauses on the newest frame (which follows new frames again).
  void last() => step(length);

  /// Plays at [speed], one of [speeds].
  void setSpeed(double speed) {
    final i = speeds.indexOf(speed);
    if (i >= 0) _setSpeedIndex(i);
  }

  void faster() => _setSpeedIndex(_speedIndex + 1);
  void slower() => _setSpeedIndex(_speedIndex - 1);

  void _setSpeedIndex(int i) {
    final clamped = i.clamp(0, speeds.length - 1);
    if (clamped == _speedIndex) return;
    // Keep the fraction of the current frame already shown.
    final before = currentDuration;
    final shown = before > Duration.zero
        ? (clock.now().difference(_frameStart).inMicroseconds /
                  before.inMicroseconds)
              .clamp(0.0, 1.0)
        : 0.0;
    _speedIndex = clamped;
    _frameStart = clock.now().subtract(currentDuration * shown);
    _schedule();
    notifyListeners();
  }

  /// (Re)arms the timer for the rest of the current frame.
  void _schedule() {
    _timer?.cancel();
    _timer = null;
    if (!_playing || _buffering || length < 2) return;
    final remaining = currentDuration - clock.now().difference(_frameStart);
    _timer = Timer(remaining.isNegative ? Duration.zero : remaining, _advance);
  }

  /// The current frame's time is up: show the next one in the range that has
  /// not failed to load, or hold until it has loaded (its preload's
  /// completion or failure calls back here).
  void _advance() {
    _timer = null;
    if (!_playing || length < 2) return;
    final next = _nextPlayable();
    // Every other frame in the range failed: stay on this one.
    if (next == null) return;
    final path = frames[next].path;
    if (!preloader.isReady(path)) {
      if (!_buffering) {
        _buffering = true;
        if (!_asked.contains(path)) _preload(path);
        notifyListeners();
      }
      return;
    }
    _buffering = false;
    _select(next);
    _frameStart = clock.now();
    _schedule();
    _preloadAhead();
  }

  /// Asks for the next [readAhead] frames playback comes to that are not
  /// held: ones a full preloader let go since the last time round.
  void _preloadAhead() {
    final start = rangeStartIndex;
    final count = rangeEndIndex - start + 1;
    for (var n = 1; n <= readAhead && n < count; n++) {
      final path = frames[start + (index - start + n) % count].path;
      if (!preloader.isReady(path) &&
          !_asked.contains(path) &&
          !_failed.contains(path)) {
        _preload(path);
      }
    }
  }

  /// The frame after the current one in the range (wrapping), skipping
  /// frames that failed to load; `null` when every other one has.
  int? _nextPlayable() {
    final start = rangeStartIndex;
    final end = rangeEndIndex;
    var i = index;
    for (var n = start; n <= end; n++) {
      i = i < start || i >= end ? start : i + 1;
      if (i == index) return null;
      if (!_failed.contains(frames[i].path)) return i;
    }
    return null;
  }

  /// Asks for [count] frames (2–60): a live source backfills older scans, a
  /// directory shows its newest [count].
  void setFrameCount(int count) {
    source.setFrameCount(count.clamp(minFrameCount, maxFrameCount));
  }

  void _select(int i) {
    if (i == index) return;
    _selecting = true;
    try {
      source.select(i);
    } finally {
      _selecting = false;
    }
    _onSource();
  }

  void _onSource() {
    final frames = source.frames;
    if (!identical(frames, _window)) {
      _window = frames;
      _durations = durations([for (final f in frames) f.scanTimeEpoch.toInt()]);
      // A pinned end of the range that left the window opens.
      if (!frames.any((f) => f.path == _trimStart)) _trimStart = null;
      if (!frames.any((f) => f.path == _trimEnd)) _trimEnd = null;
      _updateRange();
      final paths = [for (final f in frames) f.path];
      preloader.retainOnly(paths);
      _failed.retainAll(paths);
      // The range first, newest first; then the rest, newest first.
      final start = rangeStartIndex;
      final end = rangeEndIndex;
      for (var i = end; i >= start; i--) {
        _preload(paths[i]);
      }
      for (var i = paths.length - 1; i >= 0; i--) {
        if (i < start || i > end) _preload(paths[i]);
      }
    }
    if (_playing && !_selecting && frames.isNotEmpty) {
      // Keep our place: the frame we were on, or the next scan after it.
      final kept = frames.indexWhere((f) => f.path == _currentPath);
      final next = frames.indexWhere(
        (f) => f.scanTimeEpoch.toInt() > _currentScan,
      );
      final target = kept >= 0 ? kept : (next >= 0 ? next : 0);
      if (target != source.selectedIndex) {
        _select(target);
        return;
      }
    }
    if (frames.length < 2) pause();
    final current = frames.isEmpty ? null : frames[source.selectedIndex];
    _currentPath = current?.path;
    _currentScan = current?.scanTimeEpoch.toInt() ?? 0;
    preloader.focus = _currentPath;
    notifyListeners();
  }

  /// A player for [next] that carries on from this one: the same preloader,
  /// schedule and speed, and playing if this one is. The trim range stays
  /// behind (it names the old source's frames). Dispose this one after.
  RadarLoopPlayer successor(LoopSource next) {
    final player = RadarLoopPlayer(
      source: next,
      preloader: preloader,
      durations: durations,
    ).._speedIndex = _speedIndex;
    if (_playing) player.play();
    return player;
  }

  bool _disposed = false;

  @override
  void dispose() {
    _disposed = true;
    source.removeListener(_onSource);
    _timer?.cancel();
    super.dispose();
  }
}

/// Whether a frame can be shown yet.
enum FrameLoadState { ready, loading, failed }

/// `7/12 · 1×`, `7/12` or `buffering 5/12`, with the range when it is
/// trimmed (`7/12 [4–9] · 1×`); `null` for a single frame.
String? loopLabel(RadarLoopPlayer player) {
  final n = player.length;
  if (n < 2) return null;
  final range = player.isTrimmed
      ? ' [${player.rangeStartIndex + 1}–${player.rangeEndIndex + 1}]'
      : '';
  final position = '${player.index + 1}/$n$range';
  if (player.buffering) return 'buffering $position';
  if (!player.playing) return position;
  return '$position · ${speedLabel(player.speed)}';
}

/// `0.25×`, `1×`, `4×`.
String speedLabel(double speed) =>
    '${speed == speed.roundToDouble() ? speed.toInt() : speed}×';

class PlayPauseIntent extends Intent {
  const PlayPauseIntent();
}

class StepFrameIntent extends Intent {
  const StepFrameIntent(this.delta);
  final int delta;
}

class JumpFrameIntent extends Intent {
  const JumpFrameIntent({required this.newest});
  final bool newest;
}

class ChangeSpeedIntent extends Intent {
  const ChangeSpeedIntent(this.delta);
  final int delta;
}

class ChangeFrameCountIntent extends Intent {
  const ChangeFrameCountIntent(this.delta);
  final int delta;
}

/// `I` / `O` / `X`: trim the range to start or end at the current frame, or
/// clear it.
enum TrimAction { markIn, markOut, clear }

class TrimIntent extends Intent {
  const TrimIntent(this.action);
  final TrimAction action;
}

/// Loop keys for everything below it (events bubble up from the focused
/// widget): Space play/pause, ←/→ step (pauses), Home/End oldest/newest,
/// `-`/`+` (`=`) speed, `[`/`]` frame count, `I`/`O` trim start/end at the
/// current frame, `X` clear the trim.
class RadarLoopShortcuts extends StatelessWidget {
  const RadarLoopShortcuts({
    super.key,
    required this.player,
    required this.child,
  });

  final RadarLoopPlayer player;
  final Widget child;

  static const shortcuts = <ShortcutActivator, Intent>{
    SingleActivator(LogicalKeyboardKey.space): PlayPauseIntent(),
    SingleActivator(LogicalKeyboardKey.arrowLeft): StepFrameIntent(-1),
    SingleActivator(LogicalKeyboardKey.arrowRight): StepFrameIntent(1),
    SingleActivator(LogicalKeyboardKey.home): JumpFrameIntent(newest: false),
    SingleActivator(LogicalKeyboardKey.end): JumpFrameIntent(newest: true),
    CharacterActivator('-'): ChangeSpeedIntent(-1),
    CharacterActivator('+'): ChangeSpeedIntent(1),
    CharacterActivator('='): ChangeSpeedIntent(1),
    CharacterActivator('['): ChangeFrameCountIntent(-1),
    CharacterActivator(']'): ChangeFrameCountIntent(1),
    SingleActivator(LogicalKeyboardKey.keyI): TrimIntent(TrimAction.markIn),
    SingleActivator(LogicalKeyboardKey.keyO): TrimIntent(TrimAction.markOut),
    SingleActivator(LogicalKeyboardKey.keyX): TrimIntent(TrimAction.clear),
  };

  @override
  Widget build(BuildContext context) {
    return Shortcuts(
      shortcuts: shortcuts,
      child: Actions(
        actions: {
          PlayPauseIntent: CallbackAction<PlayPauseIntent>(
            onInvoke: (_) => player.togglePlay(),
          ),
          StepFrameIntent: CallbackAction<StepFrameIntent>(
            onInvoke: (i) => player.step(i.delta),
          ),
          JumpFrameIntent: CallbackAction<JumpFrameIntent>(
            onInvoke: (i) => i.newest ? player.last() : player.first(),
          ),
          ChangeSpeedIntent: CallbackAction<ChangeSpeedIntent>(
            onInvoke: (i) => i.delta > 0 ? player.faster() : player.slower(),
          ),
          ChangeFrameCountIntent: CallbackAction<ChangeFrameCountIntent>(
            onInvoke: (i) => player.setFrameCount(player.frameCount + i.delta),
          ),
          TrimIntent: CallbackAction<TrimIntent>(
            onInvoke: (i) => switch (i.action) {
              TrimAction.markIn => player.markIn(),
              TrimAction.markOut => player.markOut(),
              TrimAction.clear => player.clearTrim(),
            },
          ),
        },
        child: child,
      ),
    );
  }
}

/// The loop label alone, for sources without a next-update line.
class LoopStatusLine extends StatelessWidget {
  const LoopStatusLine({super.key, required this.player});

  final RadarLoopPlayer player;

  @override
  Widget build(BuildContext context) {
    return ListenableBuilder(
      listenable: player,
      builder: (context, _) {
        final label = loopLabel(player);
        return label == null
            ? const SizedBox.shrink()
            : InfoBlock(lines: [label]);
      },
    );
  }
}

/// An annotated viewport that plays [source] as a loop, with a
/// [LoopControlBar] docked under it: owns the [SweepCache] (released on
/// dispose) and the [RadarLoopPlayer], and installs [RadarLoopShortcuts] and
/// [RadarInfoShortcuts].
class RadarLoopView extends StatefulWidget {
  const RadarLoopView({
    super.key,
    required this.source,
    required this.config,
    this.siteIcao,
    this.bottomRight,
    this.durations = uniformFrameDurations,
    this.budgetBytes,
    this.warm,
    this.onFrame,
    this.showSweep = true,
    this.smooth = false,
    this.showControls = true,
  });

  final LoopSource source;

  /// `false` leaves out the [LoopControlBar] (the car display, which has
  /// its own controls); the map fills the space.
  final bool showControls;
  final ValueNotifier<AnnotationConfig> config;

  /// A source that may come back (the previous product): its frames stay
  /// in the sweep cache, evicted first, so switching back is instant.
  final LoopSource? warm;

  /// Each frame as it is drawn (see `RadarView.onFrame`).
  final ValueChanged<RadarFrame>? onFrame;

  /// `false` clears the radar layer (the map stays), hides the product line
  /// and legend, and empties the loop bar's timeline.
  final bool showSweep;

  /// Draws the radar smoothed (see [RadarView.smooth]).
  final bool smooth;

  /// Replaces the files' site id (live sources know theirs).
  final String? Function()? siteIcao;

  /// The bottom-right block for the player; [LoopStatusLine] by default.
  final Widget Function(RadarLoopPlayer player)? bottomRight;
  final FrameDurations durations;
  final int? budgetBytes;

  @override
  State<RadarLoopView> createState() => RadarLoopViewState();
}

class RadarLoopViewState extends State<RadarLoopView> {
  late final SweepCache<RadarSweepResource> sweeps = SweepCache.gpu(
    budgetBytes: widget.budgetBytes,
  );
  late RadarLoopPlayer player = RadarLoopPlayer(
    source: widget.source,
    preloader: sweeps,
    durations: widget.durations,
  );

  @override
  void initState() {
    super.initState();
    widget.warm?.addListener(_onWarm);
    _onWarm();
  }

  void _onWarm({bool release = true}) {
    final paths = {
      for (final f in widget.warm?.frames ?? const <LiveFrameInfo>[]) f.path,
    };
    if (paths.length != sweeps.warm.length || !paths.containsAll(sweeps.warm)) {
      sweeps.setWarm(paths, release: release);
    }
  }

  @override
  void didUpdateWidget(RadarLoopView oldWidget) {
    super.didUpdateWidget(oldWidget);
    // Before the new player trims the cache to its window: the frames of
    // the product just left stay while it is warm.
    if (!identical(oldWidget.warm, widget.warm)) {
      oldWidget.warm?.removeListener(_onWarm);
      widget.warm?.addListener(_onWarm);
      // With a new source, its player trims the cache to its window next
      // (the old warm frames may be that window: switching back).
      _onWarm(release: identical(oldWidget.source, widget.source));
    }
    // Another source (a site switch): the viewport, its view and the sweep
    // on screen stay, so the old picture shows until the new one is ready;
    // the new player carries on at the same speed.
    if (!identical(oldWidget.source, widget.source)) {
      final old = player;
      player = old.successor(widget.source);
      old.dispose();
    }
  }

  @override
  void dispose() {
    widget.warm?.removeListener(_onWarm);
    player.dispose();
    sweeps.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    // The same widget for every frame: it listens for what it shows.
    final bottomRight =
        widget.bottomRight?.call(player) ?? LoopStatusLine(player: player);
    return RadarLoopShortcuts(
      player: player,
      child: RadarInfoShortcuts(
        config: widget.config,
        // The bar sits under the map, never over it: the map and its
        // overlay corners shrink by the bar's height.
        child: Column(
          children: [
            Expanded(
              // The bar takes the navigation bar's inset; the map and its
              // corners above it don't.
              child: MediaQuery.removePadding(
                context: context,
                removeBottom: widget.showControls,
                child: ListenableBuilder(
                  listenable: widget.source,
                  builder: (context, _) {
                    final frames = widget.source.frames;
                    if (frames.isEmpty) return const SizedBox.expand();
                    return AnnotatedRadarViewport(
                      filePath: frames[widget.source.selectedIndex].path,
                      loop: frames,
                      config: widget.config,
                      sweeps: sweeps,
                      onFrame: widget.onFrame,
                      showSweep: widget.showSweep,
                      smooth: widget.smooth,
                      siteIcao: widget.siteIcao?.call(),
                      bottomRight: bottomRight,
                    );
                  },
                ),
              ),
            ),
            if (widget.showControls)
              LoopControlBar(
                player: player,
                config: widget.config,
                enabled: widget.showSweep,
              ),
          ],
        ),
      ),
    );
  }
}
