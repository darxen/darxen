import 'dart:collection';
import 'dart:math' as math;
import 'dart:typed_data';

import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart';

import '../src/perf.dart';
import 'line_mesh.dart';
import 'line_tiles.dart';
import 'map_sources.dart';
import 'radar_geometry.dart';
import 'segment_grid.dart';

/// On/off dash lengths in logical pixels.
@immutable
class DashPattern {
  const DashPattern(this.onPx, this.offPx)
    : assert(onPx > 0),
      assert(offPx > 0);

  final double onPx;
  final double offPx;

  @override
  bool operator ==(Object other) =>
      other is DashPattern && other.onPx == onPx && other.offPx == offPx;

  @override
  int get hashCode => Object.hash(onPx, offPx);
}

/// A bundled `.shp` asset and how to stroke it.
@immutable
class OverlayStyle {
  const OverlayStyle({
    required this.asset,
    required this.color,
    this.strokeWidth = 1.0,
    this.dash,
    this.minPxPerKm = 0,
    this.casing,
    this.casingWidth = 0,
  }) : assert(casingWidth >= 0);

  /// Asset key of the `.shp` file, e.g. `assets/shapefiles/states.shp`.
  final String asset;
  final Color color;

  /// Stroke width in logical pixels, independent of zoom.
  final double strokeWidth;

  /// Dash pattern in logical pixels; `null` draws solid lines.
  final DashPattern? dash;

  /// The layer is hidden when zoomed out below this scale (logical pixels
  /// per km), so a nationwide view is not a solid mesh of counties.
  final double minPxPerKm;

  /// Colour of a dark outline stroked under the line, so it stays visible
  /// over radar colours close to [color]; `null` draws no outline.
  final Color? casing;

  /// Outline width on each side of the line, logical pixels.
  final double casingWidth;

  /// Whether the layer is drawn at [pxPerKm].
  bool visibleAt(double pxPerKm) => pxPerKm >= minPxPerKm;

  @override
  bool operator ==(Object other) =>
      other is OverlayStyle &&
      other.asset == asset &&
      other.color == color &&
      other.strokeWidth == strokeWidth &&
      other.dash == dash &&
      other.minPxPerKm == minPxPerKm &&
      other.casing == casing &&
      other.casingWidth == casingWidth;

  @override
  int get hashCode => Object.hash(
    asset,
    color,
    strokeWidth,
    dash,
    minPxPerKm,
    casing,
    casingWidth,
  );
}

/// Douglas–Peucker tolerances (km) of the detail levels lines are projected
/// at, full detail first. Mirrors `darxen_core`'s
/// `DEFAULT_LOD_TOLERANCES_KM` (the bridge's `defaultLodTolerancesKm()`; an integration test checks they agree).
const lodTolerancesKm = [0.0, 0.25, 0.5, 1.0, 2.0, 4.0, 8.0, 16.0];

/// Below this scale dashed layers are stroked solid: a dash period (7 px)
/// would be longer than the features it dashes.
const minDashPxPerKm = 0.5;

/// Grid cell size for a detail level with [toleranceKm]: 40 tolerances, at
/// least 20 km, so coarse levels use coarse cells without the top of the
/// ladder growing to continent-sized ones.
double lodCellKm(double toleranceKm) => math.max(20.0, toleranceKm * 40.0);

/// A detail level's tolerance may be at most this many pixels on screen.
///
/// ¾ px rather than ½: at the widest all-layers view (0.51 px/km) it picks
/// the 1 km level instead of 0.5 km, which halves the strokes (34k → 21k
/// on a 1200 × 900 canvas around KTBW) for a deviation still under a pixel
/// on antialiased lines.
const maxLodTolerancePx = 0.75;

/// The coarsest level of [tolerancesKm] (ascending) whose tolerance is at
/// most [maxLodTolerancePx] at [pxPerKm].
int lodLevelFor(double pxPerKm, [List<double> tolerancesKm = lodTolerancesKm]) {
  var level = 0;
  for (var i = 0; i < tolerancesKm.length; i++) {
    if (tolerancesKm[i] * pxPerKm <= maxLodTolerancePx) level = i;
  }
  return level;
}

/// An overlay projected around one radar site, at one or more levels of
/// detail.
///
/// Levels are loaded one at a time, when first drawn ([prepare] loads one
/// ahead): the finest hold most of the data, and most views never need them.
/// Until a level arrives the nearest one held is drawn, and listeners are
/// told when it has.
///
/// Each level is a [SegmentGrid] (coarser levels in larger cells:
/// [lodCellKm]), so each frame strokes only the
/// cells near the visible area, at the coarsest level that still looks
/// exact ([lodLevelFor]). Dashed styles are dashed lazily per cell, level and
/// zoom octave, and stroked solid below [minDashPxPerKm].
///
/// What is drawn are [LineMesh]es of those cells, kept in [LineTiles].
class ProjectedOverlay extends ChangeNotifier {
  /// One level per tolerance (km, ascending, the first 0), each loaded by
  /// [loadLevel] when needed.
  ProjectedOverlay(
    this.style,
    this._loadLevel, {
    this.tolerancesKm = lodTolerancesKm,
  }) : _grids = List.filled(tolerancesKm.length, null);

  /// Every level already at hand.
  ProjectedOverlay.of(
    this.style,
    List<SegmentGrid> grids, {
    this.tolerancesKm = const [0.0],
  }) : assert(grids.length == tolerancesKm.length && grids.isNotEmpty),
       _loadLevel = ((level) async => grids[level]),
       _grids = List.of(grids);

  /// [style]'s asset, projected in Rust around the given site over the whole
  /// hemisphere. The asset itself crosses FFI and is parsed only the first
  /// time (see [MapSources]).
  ProjectedOverlay.around(
    OverlayStyle style, {
    required double siteLat,
    required double siteLon,
    AssetBundle? bundle,
  }) : this(style, (level) async {
         final source = await MapSources.lines(style.asset, bundle: bundle);
         final toleranceKm = lodTolerancesKm[level];
         final cellKm = lodCellKm(toleranceKm);
         final lines = await Perf.span(
           'map',
           'project_ffi',
           () => source.projectLines(
             siteLat: siteLat,
             siteLon: siteLon,
             toleranceKm: toleranceKm,
             cellKm: cellKm,
           ),
           {'asset': style.asset, 'level': level},
         );
         Perf.once('startup', 'map.first_overlay_projected');
         return SegmentGrid(
           cells: lines.cells,
           starts: lines.starts,
           coords: lines.coords,
           cellKm: cellKm,
         );
       });

  final OverlayStyle style;

  /// Simplification tolerance of each level, km.
  final List<double> tolerancesKm;

  final Future<SegmentGrid> Function(int level) _loadLevel;

  /// The levels held.
  final List<SegmentGrid?> _grids;

  /// Levels on their way.
  final Map<int, Future<void>> _loads = {};
  final RetryPause _retry = RetryPause();
  bool _disposed = false;

  /// Levels held (for tests).
  @visibleForTesting
  List<int> get loadedLevels => [
    for (final (level, grid) in _grids.indexed)
      if (grid != null) level,
  ];

  /// Loads what a view at [pxPerKm] draws, or first draws once zoomed in to
  /// where the layer shows. A failure is logged, and tried again when the
  /// layer is next drawn after a while.
  Future<void> prepare(double pxPerKm) =>
      _load(lodLevelFor(math.max(pxPerKm, style.minPxPerKm), tolerancesKm));

  Future<void> _load(int level) {
    if (_grids[level] != null) return Future.value();
    final loading = _loads[level];
    if (loading != null) return loading;
    if (_retry.isWaiting) return Future.value();
    return _loads[level] = _loadLevel(level).then(
      (grid) {
        _loads.remove(level);
        if (_disposed) return;
        _grids[level] = grid;
        notifyListeners();
      },
      onError: (Object error) {
        _loads.remove(level);
        _retry.failed();
        debugPrint('map: ${style.asset} level $level: $error');
      },
    );
  }

  /// The level to draw where [wanted] is best: it, or until it has loaded
  /// the nearest coarser one, else the nearest finer. `null` without any.
  int? _levelFor(int wanted) {
    if (_grids[wanted] != null) return wanted;
    _load(wanted);
    for (var level = wanted + 1; level < _grids.length; level++) {
      if (_grids[level] != null) return level;
    }
    for (var level = wanted - 1; level >= 0; level--) {
      if (_grids[level] != null) return level;
    }
    return null;
  }

  /// Lets go of all but the level last drawn: nothing draws this for now.
  void trim() {
    final keep = _visibleLevel;
    if (keep != null) {
      for (var level = 0; level < _grids.length; level++) {
        if (level != keep) _grids[level] = null;
      }
    }
    _dashed.clear();
    tiles.clear();
  }

  /// Level of detail last drawn.
  int get lastLevel => _visibleLevel ?? 0;
  int? _visibleLevel;

  /// Dashed cells per zoom octave (octave → cell key → dashes), least
  /// recently used octave first. Holds at most [maxCachedDashOctaves].
  final LinkedHashMap<int, Map<int, Float32List>> _dashed = LinkedHashMap();
  double? _dashedBasePxPerKm;

  /// Coarsest and finest zoom octaves that get their own dash lengths. Beyond
  /// the finest, dashes grow with zoom, which bounds work per cell.
  static const int minDashOctave = -3;
  static const int maxDashOctave = 6;

  /// Zoom octaves whose dashed cells are kept; zooming back and forth across
  /// one octave boundary does not re-dash.
  static const int maxCachedDashOctaves = 2;

  /// Dash octaves currently cached, least recently used first (for tests).
  @visibleForTesting
  Iterable<int> get cachedDashOctaves => _dashed.keys.map(_octaveOf);

  /// Whether this layer is dashed at [pxPerKm] (dashed styles go solid
  /// below [minDashPxPerKm]).
  bool isDashedAt(double pxPerKm) =>
      style.dash != null && pxPerKm >= minDashPxPerKm;

  /// Dash caches are keyed by level and octave.
  static int _dashKey(int level, int octave) => (octave + 64) * 16 + level;
  static int _octaveOf(int key) => key ~/ 16 - 64;

  /// The grid cells that can hold lines on a [canvasSize] canvas.
  static CellRange _visibleCells(
    SegmentGrid grid,
    RadarGeometry geometry,
    Size canvasSize,
  ) {
    final (x0, y0) = geometry.screenToKm(Offset.zero);
    final (x1, y1) = geometry.screenToKm(canvasSize.bottomRight(Offset.zero));
    return grid.cellRangeFor(
      Rect.fromLTRB(
        math.min(x0, x1),
        math.min(y0, y1),
        math.max(x0, x1),
        math.max(y0, y1),
      ),
    );
  }

  /// The zoom octave whose dash lengths [geometry] uses; `null` for solid.
  int? _dashOctaveFor(RadarGeometry geometry) {
    if (!isDashedAt(geometry.pxPerKm)) return null;
    return (math.log(geometry.zoom) / math.ln2).floor().clamp(
      minDashOctave,
      maxDashOctave,
    );
  }

  /// The segments of [level]'s cells in [range], dashed for [octave] (dashes
  /// stay within 1–2× of nominal on-screen length).
  Float32List _segmentsIn(
    int level,
    CellRange range,
    int? octave,
    double basePxPerKm, {
    CellRange except = CellRange.empty,
  }) {
    final grid = _grids[level]!;
    final cells = [
      for (final cell in grid.cellsIn(range))
        if (!except.contains(cellColumn(cell), cellRow(cell))) cell,
    ];
    final dash = style.dash;
    if (dash == null || octave == null) {
      return grid.concat(cells, grid.segmentsIn);
    }
    if (_dashedBasePxPerKm != basePxPerKm) {
      _dashed.clear(); // canvas resized: octave scales changed
      _dashedBasePxPerKm = basePxPerKm;
    }
    final pxPerKm = basePxPerKm * math.pow(2, octave);
    final perCell = _dashCacheFor(_dashKey(level, octave));
    return grid.concat(
      cells,
      (cell) => perCell.putIfAbsent(
        cell,
        () => dashSegments(
          grid.segmentsIn(cell),
          dash.onPx / pxPerKm,
          dash.offPx / pxPerKm,
        ),
      ),
    );
  }

  /// The segments of the cells a [canvasSize] canvas shows under [geometry]:
  /// what [meshesFor] strokes, without the rest of their tiles.
  @visibleForTesting
  Float32List segmentsFor(RadarGeometry geometry, Size canvasSize) {
    final level = _levelFor(lodLevelFor(geometry.pxPerKm, tolerancesKm));
    if (level == null) return SegmentGrid.none; // nothing yet
    _visibleLevel = level;
    return _segmentsIn(
      level,
      _visibleCells(_grids[level]!, geometry, canvasSize),
      _dashOctaveFor(geometry),
      geometry.basePxPerKm,
    );
  }

  /// The meshes drawn.
  final LineTiles tiles = LineTiles();

  /// Scales within the same 1/16 octave share a mesh: line widths then stay
  /// within 2.2 % of nominal (a few hundredths of a pixel), and a zoom
  /// gesture rebuilds fewer meshes.
  static const meshStepsPerOctave = 16;

  /// The strokes of a mesh: the casing, if any, below the line.
  late final List<LineStroke> strokes = [
    if (style.casing case final casing?)
      LineStroke(casing, style.strokeWidth + 2 * style.casingWidth),
    LineStroke(style.color, style.strokeWidth),
  ];

  /// Meshes in km that hold the lines a [canvasSize] canvas shows under
  /// [geometry]; none before any have loaded.
  List<LineMesh> meshesFor(
    RadarGeometry geometry,
    Size canvasSize, {
    double devicePixelRatio = 1,
  }) {
    final level = _levelFor(lodLevelFor(geometry.pxPerKm, tolerancesKm));
    if (level == null) return const []; // nothing yet
    _visibleLevel = level;
    final grid = _grids[level]!;
    final octave = _dashOctaveFor(geometry);
    final step = (math.log(geometry.pxPerKm) / math.ln2 * meshStepsPerOctave)
        .round();
    final pxPerKm = math.pow(2, step / meshStepsPerOctave).toDouble();
    final basePxPerKm = geometry.basePxPerKm;
    return tiles.show(
      _visibleCells(grid, geometry, canvasSize),
      cellPx: grid.cellKm * pxPerKm,
      builtFor: (level, octave, step, basePxPerKm, devicePixelRatio),
      build: (cells, except) => LineMesh.build(
        _segmentsIn(level, cells, octave, basePxPerKm, except: except),
        strokes: strokes,
        unitsPerPx: 1 / pxPerKm,
        devicePixelRatio: devicePixelRatio,
        // Square ends would bleed into dash gaps.
        squareCaps: octave == null,
      ),
    );
  }

  @override
  void dispose() {
    _disposed = true;
    tiles.clear();
    super.dispose();
  }

  /// The dash cache for [key] (level and octave), marked most recently used;
  /// evicts the least recently used beyond [maxCachedDashOctaves].
  Map<int, Float32List> _dashCacheFor(int key) {
    final cache = _dashed.remove(key) ?? <int, Float32List>{};
    _dashed[key] = cache;
    while (_dashed.length > maxCachedDashOctaves) {
      _dashed.remove(_dashed.keys.first);
    }
    return cache;
  }
}

/// Growable `float32` buffer: unboxed storage, amortised doubling.
class Float32Builder {
  Float32Builder([int initialCapacity = 64])
    : _data = Float32List(math.max(4, initialCapacity));

  Float32List _data;
  int _length = 0;

  int get length => _length;

  void add4(double a, double b, double c, double d) {
    if (_length + 4 > _data.length) {
      _data = Float32List(_data.length * 2)..setRange(0, _length, _data);
    }
    _data
      ..[_length] = a
      ..[_length + 1] = b
      ..[_length + 2] = c
      ..[_length + 3] = d;
    _length += 4;
  }

  /// A right-sized copy of the contents.
  Float32List build() => _data.sublist(0, _length);
}

/// Splits independent `[x1, y1, x2, y2, …]` segments into dashes of [on]
/// length separated by [off] gaps (same units as the coordinates).
///
/// When a segment starts where the previous one ended, the dash phase carries
/// over, so polylines dash continuously through their vertices.
Float32List dashSegments(Float32List segments, double on, double off) {
  assert(on > 0 && off > 0);
  final period = on + off;
  // Roughly one dash per period of length; grows if needed.
  final out = Float32Builder(segments.length);
  var phase = 0.0; // distance into the current on+off period
  double? lastX;
  double? lastY;

  for (var i = 0; i + 3 < segments.length; i += 4) {
    final x1 = segments[i], y1 = segments[i + 1];
    final x2 = segments[i + 2], y2 = segments[i + 3];
    if (x1 != lastX || y1 != lastY) phase = 0; // a new polyline starts
    lastX = x2;
    lastY = y2;

    final dx = x2 - x1, dy = y2 - y1;
    final length = math.sqrt(dx * dx + dy * dy);
    if (length == 0) continue;
    final ux = dx / length, uy = dy / length;

    var t = 0.0;
    while (t < length) {
      final drawing = phase < on;
      final step = math.min(length - t, drawing ? on - phase : period - phase);
      if (drawing) {
        out.add4(
          x1 + ux * t,
          y1 + uy * t,
          x1 + ux * (t + step),
          y1 + uy * (t + step),
        );
      }
      t += step;
      phase += step;
      if (phase >= period) phase -= period;
    }
  }
  return out.build();
}

/// Strokes km-space line segments over the radar, across the whole canvas
/// (the map is not clipped to the radar's range).
///
/// The km → pixel transform comes from [RadarGeometry], the same mapping that
/// feeds the radar shader, and is applied to the canvas; each layer is a
/// [LineMesh] in km, reused while the view pans within the same grid cells.
/// Lines keep a constant on-screen width at every zoom. Layers below their
/// [OverlayStyle.minPxPerKm] are skipped.
class OverlayPainter extends CustomPainter {
  OverlayPainter({
    required this.overlays,
    required this.maxRangeKm,
    this.view,
    this.devicePixelRatio = 1,
    this.mapOffsetKm = Offset.zero,
  }) : super(repaint: Listenable.merge([view, ...overlays]));

  final List<ProjectedOverlay> overlays;
  final double maxRangeKm;
  final ValueListenable<Matrix4>? view;

  /// Device pixels per logical one: how finely line edges fade.
  final double devicePixelRatio;

  /// See [RadarGeometry.shiftedKm].
  final Offset mapOffsetKm;

  /// Paint calls so far, for tests that check which layers repaint.
  @visibleForTesting
  static int paintCount = 0;

  @override
  void paint(Canvas canvas, Size size) {
    paintCount++;
    final geometry = RadarGeometry.fromView(
      size,
      maxRangeKm,
      view?.value ?? Matrix4.identity(),
    ).shiftedKm(mapOffsetKm);
    // A view squeezed to nothing has no scale to draw at.
    if (!(geometry.pxPerKm > 0 && geometry.pxPerKm.isFinite)) return;
    final pxPerKm = geometry.pxPerKm;

    canvas.save();
    canvas.clipRect(Offset.zero & size);
    geometry.applyKmTransform(canvas);

    for (final overlay in overlays) {
      if (!overlay.style.visibleAt(pxPerKm)) continue;
      final meshes = overlay.meshesFor(
        geometry,
        size,
        devicePixelRatio: devicePixelRatio,
      );
      // Stroke by stroke, so that no casing covers a neighbour's line.
      for (var stroke = 0; stroke < overlay.strokes.length; stroke++) {
        for (final mesh in meshes) {
          mesh.draw(canvas, stroke);
        }
      }
    }
    canvas.restore();
    LineTiles.buildAhead([
      for (final overlay in overlays)
        if (overlay.style.visibleAt(pxPerKm)) overlay.tiles,
    ]);
  }

  @override
  bool shouldRepaint(OverlayPainter oldDelegate) =>
      !identical(oldDelegate.overlays, overlays) ||
      oldDelegate.maxRangeKm != maxRangeKm ||
      oldDelegate.view != view ||
      oldDelegate.devicePixelRatio != devicePixelRatio ||
      oldDelegate.mapOffsetKm != mapOffsetKm;
}
