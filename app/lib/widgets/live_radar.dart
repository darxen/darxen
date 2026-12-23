import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart';

import '../src/perf.dart';
import '../src/rust/api/annotation.dart';
import '../src/rust/api/live.dart';
import '../src/rust/api/radar.dart' show RadarFrame;
import '../src/web_live_watch.dart';
import 'frame_errors.dart';
import 'my_location_button.dart';
import 'radar_info_overlay.dart';
import 'radar_loop.dart';
import 'radar_source_controller.dart';

/// The frame window of a watched `live://` source, and which frame is shown.
///
/// Fed by a stream of [LiveUpdate]s: from Rust via [LiveRadarController.live],
/// or from any `Stream` (tests use a `StreamController`, no FFI).
///
/// While [followLatest] is set (the default), every update selects the newest
/// frame. Selecting an older frame pins it: later updates keep it selected
/// while it stays in the window, and fall back to the oldest frame once it
/// drops out.
class LiveRadarController extends ChangeNotifier implements LoopSource {
  LiveRadarController(
    Stream<LiveUpdate> updates, {
    this.label = '',
    this.uri,
    this.onDispose,
    this.onFrameCount,
    this.onPaused,
    this._frameCount = 12,
  }) {
    _subscription = updates.listen(_onUpdate, onError: _onError);
  }

  /// Watches [uri] (`live://<site>[/<product>]`), keeping the newest
  /// [frameCount] scans: through the Rust monitor natively, through
  /// [WebLiveWatch] on the web (or when [useWebLiveWatch] says so). Throws
  /// for an invalid URI.
  factory LiveRadarController.live(String uri, {int frameCount = 12}) {
    if (useWebLiveWatch ?? kIsWeb) {
      final watch = WebLiveWatch(uri, frameCount: frameCount);
      return LiveRadarController(
        watch.subscribe(),
        label: liveSourceLabel(uri),
        uri: uri,
        frameCount: frameCount,
        onFrameCount: watch.setFrameCount,
        onPaused: watch.setPaused,
        onDispose: watch.stop,
      );
    }
    final watch = LiveWatch(uri: uri, frameCount: frameCount);
    return LiveRadarController(
      watch.subscribe(),
      label: liveSourceLabel(uri),
      uri: uri,
      frameCount: frameCount,
      onFrameCount: (n) => watch.setFrameCount(n: n),
      onPaused: (paused) => watch.setPaused(paused: paused),
      onDispose: () {
        watch.stop();
        watch.dispose();
      },
    );
  }

  /// Overrides the platform's choice of watcher (`true`: [WebLiveWatch]
  /// natively too, as the web build's tests do).
  @visibleForTesting
  static bool? useWebLiveWatch;

  /// `KTBW N0Q`, shown until the first update names the source.
  final String label;

  /// The `live://` URI watched, when known (for error details).
  final String? uri;

  /// Called once by [dispose] (stops the Rust watch).
  final VoidCallback? onDispose;

  /// Called by [setFrameCount] (resizes the Rust watch, which backfills).
  final ValueChanged<int>? onFrameCount;

  /// Called by [setPaused] (pauses or resumes the watch's polling).
  final ValueChanged<bool>? onPaused;

  bool _paused = false;
  bool _disposed = false;

  /// Whether polling is paused ([setPaused]).
  bool get paused => _paused;

  /// Pauses polling while the app is out of sight, or resumes it: back in
  /// view, the watch polls at once for the scans missed (at most every
  /// 20 s), and errors retry sooner than the backoff they had reached.
  void setPaused(bool paused) {
    if (paused == _paused || _disposed) return;
    _paused = paused;
    onPaused?.call(paused);
  }

  int _frameCount;

  @override
  int get frameCount => _frameCount;

  /// The cache keeps at most this many frames per product
  /// (`CacheConfig::max_frames_per_product`).
  @override
  int get maxFrameCount => RadarLoopPlayer.maxFrameCount;

  @override
  bool get isLive => true;

  /// Asks the watch for [count] frames; older scans arrive with later updates.
  @override
  void setFrameCount(int count) {
    if (count == _frameCount) return;
    _frameCount = count;
    onFrameCount?.call(count);
    notifyListeners();
  }

  late final StreamSubscription<LiveUpdate> _subscription;

  List<LiveFrameInfo> _frames = const [];
  int _selectedIndex = 0;
  bool _followLatest = true;
  LiveUpdate? _lastUpdate;
  Object? _streamError;

  /// The window, oldest scan first.
  @override
  List<LiveFrameInfo> get frames => _frames;

  /// Index into [frames] of the frame shown (0 while [frames] is empty).
  @override
  int get selectedIndex => _selectedIndex;

  /// Whether updates move the selection to the newest frame.
  bool get followLatest => _followLatest;

  LiveUpdate? get lastUpdate => _lastUpdate;

  /// An error the update stream itself reported (not a poll error).
  Object? get streamError => _streamError;

  LiveFrameInfo? get selectedFrame =>
      _frames.isEmpty ? null : _frames[_selectedIndex];

  /// Cache path of the frame shown, for `RadarViewport(filePath: …)`.
  String? get selectedPath => selectedFrame?.path;

  /// Shows frame [index]; selecting the newest one resumes following.
  @override
  void select(int index) {
    if (_frames.isEmpty) return;
    _selectedIndex = index.clamp(0, _frames.length - 1);
    _followLatest = _selectedIndex == _frames.length - 1;
    notifyListeners();
  }

  void _onUpdate(LiveUpdate update) {
    if (Perf.enabled) {
      final args = {
        'uri': uri,
        'frames': update.frames.length,
        'new': update.newFrames,
        'offline': update.offline,
        'transport': update.transport,
      };
      Perf.instant('live', 'update', args);
      Perf.once('startup', 'live.first_update', args);
      if (update.frames.isNotEmpty) {
        Perf.once('startup', 'live.first_frames', args);
      }
    }
    final pinned = selectedPath;
    _lastUpdate = update;
    _frames = update.frames;
    if (_frames.isEmpty) {
      _selectedIndex = 0;
    } else if (_followLatest) {
      _selectedIndex = _frames.length - 1;
    } else {
      final kept = _frames.indexWhere((f) => f.path == pinned);
      _selectedIndex = kept < 0 ? 0 : kept;
    }
    notifyListeners();
  }

  void _onError(Object error) {
    _streamError = error;
    notifyListeners();
  }

  @override
  void dispose() {
    _disposed = true;
    _subscription.cancel();
    onDispose?.call();
    super.dispose();
  }
}

/// `live://ktbw/n0q` → `KTBW N0Q`; `live://KTBW` → `KTBW`.
String liveSourceLabel(String uri) {
  final scheme = uri.indexOf('://');
  final rest = scheme < 0 ? uri : uri.substring(scheme + 3);
  return rest
      .split('/')
      .where((part) => part.isNotEmpty)
      .take(2)
      .join(' ')
      .toUpperCase();
}

/// A [RadarLoopView] over a [LiveRadarController]'s window: the site from
/// the live source, and a [NextUpdateLine] with the loop label in the
/// bottom-right corner.
///
/// The viewport stays mounted across updates, so pan and zoom survive, and
/// the previous sweep stays on screen until the new one is ready.
///
/// With a [sourceController], the bottom-right block says when a site
/// switch is in progress.
class LiveRadarViewport extends StatelessWidget {
  const LiveRadarViewport({
    super.key,
    required this.controller,
    required this.config,
    this.sourceController,
    this.showControls = true,
    this.loopKey,
    this.onFrame,
  });

  final LiveRadarController controller;

  /// Each frame as it is drawn, after the [sourceController] has noted it.
  final ValueChanged<RadarFrame>? onFrame;

  /// See [RadarLoopView.showControls].
  final bool showControls;

  /// The loop view's key, to reach its [RadarLoopViewState.player].
  final GlobalKey<RadarLoopViewState>? loopKey;
  final ValueNotifier<AnnotationConfig> config;
  final RadarSourceController? sourceController;

  @override
  Widget build(BuildContext context) {
    // The loop view (and its control bar) stays mounted from the start, so
    // the map's size never changes; before the first frame the message is
    // drawn over the empty map.
    final myLocation = MyLocationScope.maybeOf(context) != null;
    final view = RadarLoopView(
      key: loopKey,
      source: controller,
      showControls: showControls,
      config: config,
      warm: sourceController?.warm,
      showSweep: !(sourceController?.radarCleared ?? false),
      smooth: sourceController?.smooth ?? false,
      onFrame: sourceController == null && onFrame == null
          ? null
          : (frame) {
              sourceController?.noteFrame(frame.info);
              onFrame?.call(frame);
            },
      bottomRight: (player) {
        final line = NextUpdateLine(
          controller: controller,
          player: player,
          config: config,
        );
        final switching = sourceController;
        final status = switching == null
            ? line
            : SwitchStatusLine(controller: switching, child: line);
        if (!myLocation) return status;
        // The button sits above the status, so it moves with it.
        return Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.end,
          children: [
            const MyLocationButton(),
            const SizedBox(height: kInfoMargin),
            status,
          ],
        );
      },
    );
    return Stack(
      fit: StackFit.expand,
      children: [
        view,
        ListenableBuilder(
          listenable: controller,
          builder: (context, _) => controller.selectedPath == null
              ? Center(child: _LiveMessage(controller))
              : const SizedBox.shrink(),
        ),
      ],
    );
  }
}

/// Shown before the first frame: loading, or why there is nothing to show.
class _LiveMessage extends StatelessWidget {
  const _LiveMessage(this.controller);

  final LiveRadarController controller;

  @override
  Widget build(BuildContext context) {
    final error = FrameError.ofLive(controller);
    if (error != null) return FrameErrorLine(error: error);
    final update = controller.lastUpdate;
    final name = update == null
        ? controller.label
        : '${update.site} ${update.product}';
    return Text(
      'Loading $name…',
      textDirection: TextDirection.ltr,
      style: infoTextStyle,
    );
  }
}
