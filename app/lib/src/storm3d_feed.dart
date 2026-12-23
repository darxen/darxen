import 'dart:async';
import 'dart:collection';

import 'package:flutter/widgets.dart';

import '../widgets/live_radar.dart';
import '../widgets/radar_view.dart';
import 'clock.dart';
import 'perf.dart';
import 'rust/api/radar.dart';
import 'storm3d_volume.dart';
import 'storm_feed.dart';

export 'storm3d_volume.dart'
    show
        ReplayLevel2Api,
        Storm3DMode,
        Storm3DVolume,
        defaultStorm3DMode,
        storm3dSurfaceDbz;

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
    RadarSweepResource.create(
      await Perf.span('decode', 'ffi', () => parseRadarFile(path: path), {
        'path': path,
        'for': '3d',
      }),
    );

/// Where the reflectivity volume stands ([Storm3DLayer.volumeStatus]).
enum Storm3DVolumeStatus {
  /// Not in a volume mode, or hidden.
  off,

  /// Finding or downloading the newest volume, with none to show yet.
  loading,

  /// A volume is shown (a newer one may be loading).
  ready,

  /// The bucket has no volume for the radar today or yesterday.
  none,

  /// The first volume failed to load; the next poll tries again.
  failed,
}

/// What the 3D view shows (`D`), by its [mode]:
///
/// * [Storm3DMode.echoTops]: watches the shown radar's echo tops like a
///   radar loop, and gives each radar frame its volume's ([heightsFor]).
/// * [Storm3DMode.reflectivity] and [Storm3DMode.surfaces]: polls the
///   Level II bucket for the radar's newest volume ([volumePoll] apart,
///   while in sight) and keeps it resampled and uploaded ([volume]); one
///   volume, whatever frame is shown. The surfaces are drawn at the levels
///   switched on ([surfaces]).
///
/// Off by default ([visible]). TDWRs have neither: there [available] is
/// false and nothing is watched. Hidden, nothing is watched and everything
/// uploaded is released.
class Storm3DLayer extends ChangeNotifier {
  Storm3DLayer({
    Storm3DWatchFactory? open,
    Storm3DLoader? load,
    Level2Api? level2,
    Storm3DMode? mode,
    this.volumePoll = const Duration(minutes: 2),
  }) : _open =
           open ?? ((uri, n) => LiveRadarController.live(uri, frameCount: n)),
       _loadFile = load ?? _load,
       _level2 = level2,
       _mode = mode ?? defaultStorm3DMode();

  final Storm3DWatchFactory _open;
  final Storm3DLoader _loadFile;
  Level2Api? _level2;
  Level2Api get _api => _level2 ??= BucketLevel2Api();

  /// The real time between volume polls in a replay running [speed] times
  /// as fast: two simulated minutes, at least 10 s (2 min when stopped).
  static Duration replayVolumePoll(double speed) => speed <= 1
      ? const Duration(minutes: 2)
      : Duration(milliseconds: (120000 / speed).round().clamp(10000, 120000));

  /// How often the newest volume is looked for.
  final Duration volumePoll;

  Storm3DMode _mode;

  /// What the view shows.
  Storm3DMode get mode => _mode;

  final Set<int> _surfaces = {...storm3dSurfaceDbz};

  /// The surface levels on, dBZ, lowest first: all of
  /// [storm3dSurfaceDbz] to start with.
  List<int> get surfaces => [
    for (final dbz in storm3dSurfaceDbz)
      if (_surfaces.contains(dbz)) dbz,
  ];

  /// Switches the surface at [dbz] on or off.
  void toggleSurface(int dbz) {
    if (!storm3dSurfaceDbz.contains(dbz)) return;
    if (!_surfaces.remove(dbz)) _surfaces.add(dbz);
    notifyListeners();
  }

  /// Called when [setMode] changes the mode (the app saves it).
  ValueChanged<Storm3DMode>? onMode;

  void setMode(Storm3DMode mode) {
    if (mode == _mode) return;
    _mode = mode;
    _sync();
    notifyListeners();
    onMode?.call(mode);
  }

  /// The saved mode ([Storm3DMode.name]), when there is one; unknown names
  /// keep the default.
  /// How many times their true height storms are drawn: 1 to 10, 3 to
  /// start with.
  double get exaggeration => _exaggeration;
  double _exaggeration = 3;

  /// Called when [setExaggeration] changes it (the app saves it).
  ValueChanged<double>? onExaggeration;

  void setExaggeration(double times) {
    final t = times.clamp(1.0, 10.0);
    if (t == _exaggeration) return;
    _exaggeration = t;
    notifyListeners();
    onExaggeration?.call(t);
  }

  /// Takes the saved height, without saving it again.
  void restoreExaggeration(double? times) {
    if (times == null || !times.isFinite) return;
    _exaggeration = times.clamp(1.0, 10.0);
    notifyListeners();
  }

  void restoreMode(String? name) {
    final mode = Storm3DMode.values.asNameMap()[name];
    if (mode == null || mode == _mode) return;
    _mode = mode;
    _sync();
    notifyListeners();
  }

  bool _visible = false;

  /// Whether the 3D view is on (`D`).
  bool get visible => _visible;

  void toggle() {
    Perf.instant('ui', 'toggle_3d', {'on': !_visible});
    _visible = !_visible;
    _sync();
    notifyListeners();
  }

  String? _site;
  bool _tdwr = false;
  int _frameCount = 12;

  /// The followed site, upper case.
  String? get site => _site;

  /// Whether the followed site has echo tops and Level II (a WSR-88D).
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
    _syncVolume();
  }

  void _sync() {
    _syncVolume();
    final want = shown && _mode == Storm3DMode.echoTops ? _site : null;
    if (want != _watchedSite) {
      _stopWatch();
      _watchedSite = want;
      if (want == null) {
        _releaseHeights();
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
    _releaseHeights();
    _releaseVolume();
  }

  void _releaseHeights() {
    for (final h in _heights.values) {
      h.dispose();
    }
    _heights.clear();
    _paths.clear();
  }

  // The reflectivity volume.

  String? _volumeSite;
  Timer? _volumeTimer;
  Storm3DVolume? _volume;
  Level2Key? _volumeKey;
  bool _polling = false;
  Storm3DVolumeStatus _volumeStatus = Storm3DVolumeStatus.off;

  /// Where the reflectivity volume stands.
  Storm3DVolumeStatus get volumeStatus =>
      shown && _mode.usesVolume ? _volumeStatus : Storm3DVolumeStatus.off;

  /// The newest volume, uploaded, in the volume modes.
  Storm3DVolume? get volume => shown && _mode.usesVolume ? _volume : null;

  void _syncVolume() {
    final want = shown && _mode.usesVolume ? _site : null;
    if (want != _volumeSite) {
      _volumeTimer?.cancel();
      _volumeTimer = null;
      _releaseVolume();
      _volumeSite = want;
      if (want == null) {
        _volumeStatus = Storm3DVolumeStatus.off;
        return;
      }
      _volumeStatus = Storm3DVolumeStatus.loading;
    }
    if (want == null || !_foreground) {
      _volumeTimer?.cancel();
      _volumeTimer = null;
      return;
    }
    if (_volumeTimer == null) {
      _volumeTimer = Timer.periodic(volumePoll, (_) => _pollVolume());
      unawaited(_pollVolume());
    }
  }

  void _releaseVolume() {
    _volume?.dispose();
    _volume = null;
    _volumeKey = null;
  }

  void _setVolumeStatus(Storm3DVolumeStatus status) {
    if (status == _volumeStatus) return;
    _volumeStatus = status;
    notifyListeners();
  }

  /// Looks for a newer volume, and loads it.
  Future<void> _pollVolume() async {
    final site = _volumeSite;
    if (site == null || _polling) return;
    _polling = true;
    bool stale() => _volumeSite != site;
    try {
      final now = clock.now();
      final api = _api;
      Level2Key? newest;
      for (final url in api.listUrls(site, now, _volumeKey?.key)) {
        newest = api.newest(await getText(api, url), site, now);
        if (stale()) return;
        // Yesterday's only while nothing is known from today.
        if (newest != null || _volumeKey != null) break;
      }
      if (newest == null || newest.key == _volumeKey?.key) {
        if (_volume == null) _setVolumeStatus(Storm3DVolumeStatus.none);
        return;
      }
      if (_volume == null) _setVolumeStatus(Storm3DVolumeStatus.loading);
      final bytes = await api.get(newest.url);
      if (stale()) return;
      final built = await api.build(bytes);
      if (stale()) {
        built.release?.call();
        return;
      }
      final volume = await Storm3DVolume.create(built);
      if (stale()) {
        volume.dispose();
        return;
      }
      _volume?.dispose();
      _volume = volume;
      _volumeKey = newest;
      _volumeStatus = Storm3DVolumeStatus.ready;
      notifyListeners();
    } catch (error) {
      debugPrint('3D volume: $site: $error');
      if (!stale() && _volume == null) {
        _setVolumeStatus(Storm3DVolumeStatus.failed);
      }
    } finally {
      _polling = false;
    }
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
    _volumeTimer?.cancel();
    _volumeSite = null;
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
