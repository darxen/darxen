import 'dart:async';

import 'package:flutter/widgets.dart';

import '../src/rust/api/live.dart';
import 'radar_viewport.dart';

/// The frame window of a watched `live://` source, and which frame is shown.
///
/// Fed by a stream of [LiveUpdate]s: from Rust via [LiveRadarController.live],
/// or from any `Stream` (tests use a `StreamController`, no FFI).
///
/// While [followLatest] is set (the default), every update selects the newest
/// frame. Selecting an older frame pins it: later updates keep it selected
/// while it stays in the window, and fall back to the oldest frame once it
/// drops out.
class LiveRadarController extends ChangeNotifier {
  LiveRadarController(Stream<LiveUpdate> updates, {this.label = '', this.onDispose}) {
    _subscription = updates.listen(_onUpdate, onError: _onError);
  }

  /// Watches [uri] (`live://<site>[/<product>]`) through the Rust monitor,
  /// keeping the newest [frameCount] scans. Throws for an invalid URI.
  factory LiveRadarController.live(String uri, {int frameCount = 12}) {
    final watch = LiveWatch(uri: uri, frameCount: frameCount);
    return LiveRadarController(
      watch.subscribe(),
      label: liveSourceLabel(uri),
      onDispose: () {
        watch.stop();
        watch.dispose();
      },
    );
  }

  /// `KTBW N0Q`, shown until the first update names the source.
  final String label;

  /// Called once by [dispose] (stops the Rust watch).
  final VoidCallback? onDispose;

  late final StreamSubscription<LiveUpdate> _subscription;

  List<LiveFrameInfo> _frames = const [];
  int _selectedIndex = 0;
  bool _followLatest = true;
  LiveUpdate? _lastUpdate;
  Object? _streamError;

  /// The window, oldest scan first.
  List<LiveFrameInfo> get frames => _frames;

  /// Index into [frames] of the frame shown (0 while [frames] is empty).
  int get selectedIndex => _selectedIndex;

  /// Whether updates move the selection to the newest frame.
  bool get followLatest => _followLatest;

  LiveUpdate? get lastUpdate => _lastUpdate;

  /// An error the update stream itself reported (not a poll error).
  Object? get streamError => _streamError;

  LiveFrameInfo? get selectedFrame => _frames.isEmpty ? null : _frames[_selectedIndex];

  /// Cache path of the frame shown, for `RadarViewport(filePath: …)`.
  String? get selectedPath => selectedFrame?.path;

  /// Shows frame [index]; selecting the newest one resumes following.
  void select(int index) {
    if (_frames.isEmpty) return;
    _selectedIndex = index.clamp(0, _frames.length - 1);
    _followLatest = _selectedIndex == _frames.length - 1;
    notifyListeners();
  }

  void _onUpdate(LiveUpdate update) {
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
    _subscription.cancel();
    onDispose?.call();
    super.dispose();
  }
}

/// `live://ktbw/n0q` → `KTBW N0Q`; `live://KTBW` → `KTBW`.
String liveSourceLabel(String uri) {
  final scheme = uri.indexOf('://');
  final rest = scheme < 0 ? uri : uri.substring(scheme + 3);
  return rest.split('/').where((part) => part.isNotEmpty).take(2).join(' ').toUpperCase();
}

const _errorColor = Color(0xFFFF6E6E);
const _textColor = Color(0xFFE6E6E6);

/// A [RadarViewport] on the selected frame of a [LiveRadarController], with a
/// [LiveStatusChip] in the top-left corner.
///
/// The viewport stays mounted across updates, so pan and zoom survive, and
/// the previous sweep stays on screen until the new one is uploaded.
class LiveRadarViewport extends StatelessWidget {
  const LiveRadarViewport({super.key, required this.controller});

  final LiveRadarController controller;

  @override
  Widget build(BuildContext context) {
    return ListenableBuilder(
      listenable: controller,
      builder: (context, _) {
        final path = controller.selectedPath;
        if (path == null) {
          return Center(child: _LiveMessage(controller));
        }
        return Stack(
          fit: StackFit.expand,
          children: [
            RadarViewport(filePath: path),
            Positioned(top: 8, left: 8, child: LiveStatusChip(controller: controller)),
          ],
        );
      },
    );
  }
}

/// Shown before the first frame: loading, or why there is nothing to show.
class _LiveMessage extends StatelessWidget {
  const _LiveMessage(this.controller);

  final LiveRadarController controller;

  @override
  Widget build(BuildContext context) {
    final update = controller.lastUpdate;
    final error = controller.streamError ?? update?.error;
    final name = update == null ? controller.label : '${update.site} ${update.product}';
    return Text(
      error == null ? 'Loading $name…' : '$name: $error',
      textDirection: TextDirection.ltr,
      style: TextStyle(color: error == null ? _textColor : _errorColor),
    );
  }
}

/// One line of live status: `KTBW N0Q · 14:32Z · next 14:38Z`, plus
/// `· offline (cached)` when the server is unreachable, or the error when
/// there are no frames at all.
class LiveStatusChip extends StatelessWidget {
  const LiveStatusChip({super.key, required this.controller});

  final LiveRadarController controller;

  @override
  Widget build(BuildContext context) {
    final update = controller.lastUpdate;
    final frame = controller.selectedFrame;
    final error = controller.streamError ?? update?.error;
    final String text;
    final bool isError;
    if (update == null) {
      (text, isError) = ('${controller.label} · loading…', false);
    } else if (frame == null && error != null) {
      (text, isError) = ('${update.site} ${update.product} · $error', true);
    } else {
      final parts = [
        '${update.site} ${update.product}',
        if (frame != null) utcClock(frame.scanTimeEpoch.toInt()),
        'next ${utcClock(update.nextCheckEpoch.toInt())}',
        if (update.offline) 'offline (cached)',
      ];
      (text, isError) = (parts.join(' · '), false);
    }
    return DecoratedBox(
      decoration: BoxDecoration(
        color: const Color(0xB0000000),
        borderRadius: BorderRadius.circular(4),
      ),
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 3),
        child: Text(
          text,
          textDirection: TextDirection.ltr,
          style: TextStyle(color: isError ? _errorColor : _textColor, fontSize: 12.5),
        ),
      ),
    );
  }
}

/// Unix seconds → `14:32Z`.
@visibleForTesting
String utcClock(int epochSeconds) {
  final t = DateTime.fromMillisecondsSinceEpoch(epochSeconds * 1000, isUtc: true);
  String two(int n) => n.toString().padLeft(2, '0');
  return '${two(t.hour)}:${two(t.minute)}Z';
}
