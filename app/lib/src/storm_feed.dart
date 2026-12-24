import 'dart:async';
import 'dart:collection';

import 'package:flutter/widgets.dart';

import '../widgets/live_radar.dart';
import '../widgets/radar_geometry.dart';
import 'perf.dart';
import 'rust/api/storms.dart';

/// The storm cell products, by their aliases: storm tracking (58 STI), hail
/// (59 HI), mesocyclones (141 MD) and tornado vortex signatures (61 TVS).
const stormProducts = ['NST', 'NHI', 'NMD', 'NTV'];

/// How much older than a radar frame a scene may be and still be shown
/// with it (`darxen_core::storms::SCENE_MAX_AGE_SECS`).
const stormSceneMaxAgeSecs = 600;

/// Which scene of [volumes] goes with a frame of the volume starting at
/// [frameVolume] (Unix seconds): the same volume (a SAILS cut belongs to
/// its volume), else the newest up to [stormSceneMaxAgeSecs] older; else
/// none (`darxen_core::storms::scene_for_volume`).
int? sceneForVolume(int frameVolume, Iterable<int> volumes) {
  int? best;
  for (final v in volumes) {
    if (v <= frameVolume &&
        frameVolume - v <= stormSceneMaxAgeSecs &&
        (best == null || v > best))
      best = v;
  }
  return best;
}

/// Which storm layers are drawn.
@immutable
class StormLayers {
  const StormLayers({
    this.tracks = true,
    this.hail = true,
    this.mesos = true,
    this.tvs = true,
  });

  /// Past tracks and forecasts.
  final bool tracks;

  /// Hail markers (only for a probability of hail of 30 % or more).
  final bool hail;
  final bool mesos;
  final bool tvs;

  StormLayers copyWith({bool? tracks, bool? hail, bool? mesos, bool? tvs}) =>
      StormLayers(
        tracks: tracks ?? this.tracks,
        hail: hail ?? this.hail,
        mesos: mesos ?? this.mesos,
        tvs: tvs ?? this.tvs,
      );

  @override
  bool operator ==(Object other) =>
      other is StormLayers &&
      other.tracks == tracks &&
      other.hail == hail &&
      other.mesos == mesos &&
      other.tvs == tvs;

  @override
  int get hashCode => Object.hash(tracks, hail, mesos, tvs);
}

/// Opens a watch of one storm product (`live://KTBW/NST`); tests pass fakes.
typedef StormWatchFactory = LiveRadarController Function(
  String uri,
  int frameCount,
);

/// Joins one volume's storm files (`api::storms::parse_storm_scene`).
typedef StormSceneParser = Future<StormSceneDto> Function(List<String> paths);

/// What a tap found: a storm cell, or a mesocyclone in none.
@immutable
class StormHit {
  const StormHit({this.cell, this.meso});

  final StormCellDto? cell;
  final StormMesoDto? meso;
}

/// The storm-cell overlays of the shown radar: watches the four storm
/// products of [follow]'s site like a radar loop, joins each volume's files
/// into a [StormSceneDto] once, and gives each radar frame its volume's
/// scene ([sceneFor]).
///
/// Off by default ([visible]): the four watches fetch on every volume, which
/// is only worth it in severe weather. `K` shows and hides the whole group
/// ([toggle]); hidden, nothing is watched. [layers] picks the parts. TDWRs publish none of these products: there
/// [available] is false and nothing is watched.
class StormLayer extends ChangeNotifier {
  StormLayer({
    StormWatchFactory? open,
    StormSceneParser? parse,
    this._visible = false,
  }) : _open =
           open ?? ((uri, n) => LiveRadarController.live(uri, frameCount: n)),
       _parse = parse ?? ((paths) => parseStormScene(paths: paths));

  final StormWatchFactory _open;
  final StormSceneParser _parse;

  bool _visible;

  /// Whether the group is shown (`K`).
  bool get visible => _visible;

  void toggle() {
    Perf.instant('ui', 'toggle_storms', {'on': !_visible});
    _visible = !_visible;
    _sync();
    notifyListeners();
  }

  StormLayers _layers = const StormLayers();
  StormLayers get layers => _layers;

  set layers(StormLayers value) {
    if (value == _layers) return;
    _layers = value;
    notifyListeners();
  }

  String? _site;
  bool _tdwr = false;
  int _frameCount = 12;

  /// The followed site, upper case.
  String? get site => _site;

  /// Whether the followed site has storm products (a WSR-88D).
  bool get available => _site != null && !_tdwr;

  /// Follows the shown radar: its site, whether it is a TDWR, and the
  /// loop's length (the storm window is as long).
  void follow({required String? site, bool tdwr = false, int frameCount = 12}) {
    final changed = site != _site || tdwr != _tdwr;
    _site = site;
    _tdwr = tdwr;
    _frameCount = frameCount;
    if (changed) {
      _generation++;
      _scenes.clear();
      _signatures.clear();
      _parsing.clear();
      _failed.clear();
      notifyListeners();
    }
    _sync();
  }

  final List<LiveRadarController> _watches = [];
  bool _foreground = true;

  /// Whether the app is in sight: the storm watches poll only then, as the
  /// radar's do ([LiveRadarController.setPaused]).
  void setForeground(bool foreground) {
    if (foreground == _foreground) return;
    _foreground = foreground;
    for (final w in _watches) {
      w.setPaused(!foreground);
    }
  }

  String? _watchedSite;

  /// How long to wait for every new watch to say what it has before parsing
  /// volumes again with only some of their files.
  static const settleTime = Duration(seconds: 2);
  Timer? _settling;

  /// Whether the files known are all there are, as far as can be told.
  bool get _settled =>
      _settling == null || _watches.every((w) => w.lastUpdate != null);

  /// Starts, resizes or stops the watches to match what is wanted.
  void _sync() {
    final want = _visible && available ? _site : null;
    if (want != _watchedSite) {
      _stopWatches();
      _watchedSite = want;
      if (want == null) return;
      for (final product in stormProducts) {
        try {
          _watches.add(
            _open('live://$want/$product', _frameCount)
              ..setPaused(!_foreground)
              ..addListener(_onWindow),
          );
        } catch (error) {
          debugPrint('storms: $want $product: $error');
        }
      }
      _settling = Timer(settleTime, () {
        _settling = null;
        _onWindow();
      });
      _onWindow();
      return;
    }
    for (final w in _watches) {
      w.setFrameCount(_frameCount);
    }
  }

  void _stopWatches() {
    _settling?.cancel();
    _settling = null;
    for (final w in _watches) {
      w.removeListener(_onWindow);
      w.dispose();
    }
    _watches.clear();
    _failed.clear();
  }

  /// Scenes by volume start.
  final SplayTreeMap<int, StormSceneDto> _scenes = SplayTreeMap();

  /// The files each scene was made from.
  final Map<int, String> _signatures = {};

  /// The volumes being parsed. Files that arrive meanwhile wait for the
  /// parse to end, then go into one more.
  final Set<int> _parsing = {};

  /// Files that couldn't be parsed: not tried again until shown anew.
  final Map<int, String> _failed = {};

  /// Tells parses of an earlier site from the current ones.
  int _generation = 0;

  /// The volumes with a scene, oldest first.
  @visibleForTesting
  List<int> get volumes => _scenes.keys.toList();

  /// Groups the watches' files by volume and parses what is new.
  ///
  /// New watches report one after the other. Until all have, a volume is
  /// parsed only if it has no scene to show yet: another watch is about to
  /// add to its files, or to complete the set a kept scene was made from.
  void _onWindow() {
    final site = _watchedSite;
    if (site == null) return;
    final settled = _settled;
    final generation = _generation;
    final byVolume = <int, List<String>>{};
    for (final w in _watches) {
      for (final f in w.frames) {
        byVolume.putIfAbsent(f.scanTimeEpoch.toInt(), () => []).add(f.path);
      }
    }
    // Volumes that left the window go, once every watch has said what its
    // window is (new watches start empty: kept scenes stay until then).
    if (_watches.every((w) => w.lastUpdate != null)) {
      var dropped = false;
      for (final v
          in _scenes.keys.where((v) => !byVolume.containsKey(v)).toList()) {
        _scenes.remove(v);
        dropped = true;
      }
      _signatures.removeWhere((v, _) => !byVolume.containsKey(v));
      _failed.removeWhere((v, _) => !byVolume.containsKey(v));
      if (dropped) notifyListeners();
    }
    for (final MapEntry(key: volume, value: paths) in byVolume.entries) {
      paths.sort();
      final signature = paths.join('\n');
      if (_signatures[volume] == signature || _failed[volume] == signature)
        continue;
      if (!settled && _scenes.containsKey(volume)) continue;
      if (!_parsing.add(volume)) continue;
      final span = Perf.begin('storm', 'parse', {'files': paths.length});
      _parse(paths).then(
        (scene) {
          span.end();
          if (generation != _generation) return; // another site's
          _parsing.remove(volume);
          _scenes[volume] = scene;
          _signatures[volume] = signature;
          notifyListeners();
          _onWindow(); // files that came meanwhile
        },
        onError: (Object error) {
          span.end();
          if (generation != _generation) return;
          _parsing.remove(volume);
          _failed[volume] = signature;
          debugPrint(
            'storms: $site ${DateTime.fromMillisecondsSinceEpoch(volume * 1000, isUtc: true)}: $error',
          );
        },
      );
    }
  }

  /// The scene for a radar frame of the volume starting at [frameVolume]
  /// (Unix seconds), if the group is shown and one matches.
  StormSceneDto? sceneFor(int frameVolume) {
    if (!_visible || !available) return null;
    final v = sceneForVolume(frameVolume, _scenes.keys);
    return v == null ? null : _scenes[v];
  }

  /// The cell or mesocyclone within [radiusPx] of screen [point], nearest
  /// first, in the scene for [frameVolume].
  StormHit? hitTest(
    int frameVolume,
    RadarGeometry geometry,
    Offset point, {
    double radiusPx = 12,
  }) {
    final scene = sceneFor(frameVolume);
    if (scene == null) return null;
    double distance(double x, double y) =>
        (geometry.kmToScreen(x, y) - point).distance;
    StormHit? best;
    var bestPx = radiusPx;
    for (final c in scene.cells) {
      final d = distance(c.xKm, c.yKm);
      if (d <= bestPx) {
        (best, bestPx) = (StormHit(cell: c), d);
      }
    }
    if (_layers.mesos) {
      for (final m in scene.mesos) {
        final d = distance(m.xKm, m.yKm);
        if (d <= bestPx) {
          final cell = scene.cells.where((c) => c.id == m.stormId).firstOrNull;
          (best, bestPx) = (
            StormHit(cell: cell, meso: cell == null ? m : null),
            d,
          );
        }
      }
    }
    return best;
  }

  @override
  void dispose() {
    _generation++;
    _stopWatches();
    _watchedSite = null;
    super.dispose();
  }
}

/// Makes a [StormLayer] available to the viewports below.
class StormScope extends InheritedNotifier<StormLayer> {
  const StormScope({super.key, required StormLayer layer, required super.child})
    : super(notifier: layer);

  /// The layer, rebuilding [context] when it changes.
  static StormLayer? maybeOf(BuildContext context) =>
      context.dependOnInheritedWidgetOfExactType<StormScope>()?.notifier;

  /// The layer, without a dependency.
  static StormLayer? read(BuildContext context) =>
      context.getInheritedWidgetOfExactType<StormScope>()?.notifier;
}
