import 'dart:async';
import 'dart:collection';

import 'package:flutter/widgets.dart';

import '../widgets/live_radar.dart';
import '../widgets/radar_view.dart';
import 'rust/api/radar.dart';
import 'storm_feed.dart';

/// The product the 3D view stands the storms on: the high-resolution echo
/// tops (135), one per volume, at WSR-88Ds only.
const storm3dProduct = 'EET';

/// Opens a watch of the echo tops (`live://KTBW/EET`); tests pass fakes.
typedef Storm3DWatchFactory = LiveRadarController Function(
  String uri,
  int frameCount,
);

/// Decodes one echo tops file and uploads its levels and palette.
typedef Storm3DLoader = Future<RadarSweepResource> Function(String path);

Future<RadarSweepResource> _load(String path) async =>
    RadarSweepResource.create(await parseRadarFile(path: path));

/// The heights behind the 3D view (`D`): watches the shown radar's echo
/// tops like a radar loop while the view is on, and gives each radar frame
/// its volume's ([heightsFor]).
///
/// Off by default ([visible]). TDWRs publish no echo tops: there
/// [available] is false and nothing is watched. Hidden, nothing is watched
/// and the uploaded heights are released.
class Storm3DLayer extends ChangeNotifier {
  Storm3DLayer({Storm3DWatchFactory? open, Storm3DLoader? load})
    : _open =
          open ?? ((uri, n) => LiveRadarController.live(uri, frameCount: n)),
      _loadFile = load ?? _load;

  final Storm3DWatchFactory _open;
  final Storm3DLoader _loadFile;

  bool _visible = false;

  /// Whether the 3D view is on (`D`).
  bool get visible => _visible;

  void toggle() {
    _visible = !_visible;
    _sync();
    notifyListeners();
  }

  String? _site;
  bool _tdwr = false;
  int _frameCount = 12;

  /// The followed site, upper case.
  String? get site => _site;

  /// Whether the followed site has echo tops (a WSR-88D).
  bool get available => _site != null && !_tdwr;

  /// Why the switch is disabled, or `null` when it isn't.
  String? get unavailableReason =>
      _site != null && _tdwr ? '3D needs a WSR-88D' : null;

  /// Whether 3D is on and can be drawn at the followed site.
  bool get shown => _visible && available;

  /// Follows the shown radar: its site, whether it is a TDWR, and the
  /// loop's length (the echo tops window is as long).
  void follow({required String? site, bool tdwr = false, int frameCount = 12}) {
    final changed = site != _site || tdwr != _tdwr;
    _site = site;
    _tdwr = tdwr;
    _frameCount = frameCount;
    if (changed) {
      _release();
      notifyListeners();
    }
    _sync();
  }

  LiveRadarController? _watch;
  String? _watchedSite;
  bool _foreground = true;

  /// Whether the app is in sight: the watch polls only then.
  void setForeground(bool foreground) {
    if (foreground == _foreground) return;
    _foreground = foreground;
    _watch?.setPaused(!foreground);
  }

  void _sync() {
    final want = shown ? _site : null;
    if (want != _watchedSite) {
      _stopWatch();
      _watchedSite = want;
      if (want == null) {
        _release();
        return;
      }
      try {
        _watch = _open('live://$want/$storm3dProduct', _frameCount)
          ..setPaused(!_foreground)
          ..addListener(_onWindow);
      } catch (error) {
        debugPrint('3D: $want: $error');
      }
      _onWindow();
      return;
    }
    _watch?.setFrameCount(_frameCount);
  }

  void _stopWatch() {
    _watch
      ?..removeListener(_onWindow)
      ..dispose();
    _watch = null;
  }

  /// Uploaded heights by volume start.
  final SplayTreeMap<int, RadarSweepResource> _heights = SplayTreeMap();

  /// Each volume's file, as last loaded or being loaded.
  final Map<int, String> _paths = {};

  /// The volumes with heights, oldest first.
  @visibleForTesting
  List<int> get volumes => _heights.keys.toList();

  void _onWindow() {
    final watch = _watch;
    final site = _watchedSite;
    if (watch == null) return;
    final byVolume = <int, String>{
      for (final f in watch.frames) f.scanTimeEpoch.toInt(): f.path,
    };
    if (watch.lastUpdate != null) {
      var dropped = false;
      for (final v
          in _heights.keys.where((v) => !byVolume.containsKey(v)).toList()) {
        _heights.remove(v)!.dispose();
        dropped = true;
      }
      _paths.removeWhere((v, _) => !byVolume.containsKey(v));
      if (dropped) notifyListeners();
    }
    for (final MapEntry(key: volume, value: path) in byVolume.entries) {
      if (_paths[volume] == path) continue;
      _paths[volume] = path;
      _loadFile(path).then(
        (heights) {
          // A stale load (another site, a newer file, hidden) is dropped.
          if (_watchedSite != site || _paths[volume] != path) {
            heights.dispose();
            return;
          }
          _heights.remove(volume)?.dispose();
          _heights[volume] = heights;
          notifyListeners();
        },
        onError: (Object error) {
          debugPrint('3D: $site $volume: $error');
        },
      );
    }
  }

  void _release() {
    for (final h in _heights.values) {
      h.dispose();
    }
    _heights.clear();
    _paths.clear();
  }

  /// The echo tops for a radar frame of the volume starting at
  /// [frameVolume] (Unix seconds): the same volume, else the newest up to
  /// 10 minutes older ([sceneForVolume]), else none.
  RadarSweepResource? heightsFor(int frameVolume) {
    if (!shown) return null;
    final v = sceneForVolume(frameVolume, _heights.keys);
    return v == null ? null : _heights[v];
  }

  @override
  void dispose() {
    _stopWatch();
    _watchedSite = null;
    _release();
    super.dispose();
  }
}

/// Makes a [Storm3DLayer] available to the viewports and toolbar below.
class Storm3DScope extends InheritedNotifier<Storm3DLayer> {
  const Storm3DScope({
    super.key,
    required Storm3DLayer layer,
    required super.child,
  }) : super(notifier: layer);

  /// The layer, rebuilding [context] when it changes.
  static Storm3DLayer? maybeOf(BuildContext context) =>
      context.dependOnInheritedWidgetOfExactType<Storm3DScope>()?.notifier;

  /// The layer, without a dependency.
  static Storm3DLayer? read(BuildContext context) =>
      context.getInheritedWidgetOfExactType<Storm3DScope>()?.notifier;
}
