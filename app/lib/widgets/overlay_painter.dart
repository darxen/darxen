import 'dart:collection';
import 'dart:math' as math;
import 'dart:typed_data';

import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart';

import '../src/perf.dart';
import 'line_mesh.dart';
import 'map_sources.dart';
import 'radar_geometry.dart';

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
/// The buffer to draw is rebuilt only when the level, visible cell range or
/// dash octave changes, and its [LineMesh] also when the scale does, not on
/// every paint.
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
    _visible = null;
    _meshSegments = null;
    _mesh?.dispose();
    _mesh = null;
  }

  /// Level of detail drawn by the last [segmentsFor] call.
  int get lastLevel => _visibleLevel ?? 0;

  /// Dashed cells per zoom octave (octave → cell key → dashes), least
  /// recently used octave first. Holds at most [maxCachedDashOctaves].
  final LinkedHashMap<int, Map<int, Float32List>> _dashed = LinkedHashMap();
  double? _dashedBasePxPerKm;

  /// Visible buffer from the last call, and what it was built for.
  Float32List? _visible;
  CellRange? _visibleRange;
  int? _visibleOctave;
  int? _visibleLevel;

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

  /// The segments to stroke for a [canvasSize] canvas under [geometry]: those
  /// in grid cells overlapping the visible area, dashed for the current zoom
  /// octave when the style is dashed (dashes stay within 1–2× of nominal
  /// on-screen length).
  ///
  /// Returns the same buffer while the visible cell range and octave are
  /// unchanged, so painting at frame rate allocates nothing.
  Float32List segmentsFor(RadarGeometry geometry, Size canvasSize) {
    final level = _levelFor(lodLevelFor(geometry.pxPerKm, tolerancesKm));
    if (level == null) return SegmentGrid._empty; // nothing yet
    final grid = _grids[level]!;
    final (x0, y0) = geometry.screenToKm(Offset.zero);
    final (x1, y1) = geometry.screenToKm(canvasSize.bottomRight(Offset.zero));
    final range = grid.cellRangeFor(
      Rect.fromLTRB(
        math.min(x0, x1),
        math.min(y0, y1),
        math.max(x0, x1),
        math.max(y0, y1),
      ),
    );

    final dash = isDashedAt(geometry.pxPerKm) ? style.dash : null;
    int? octave;
    if (dash != null) {
      if (_dashedBasePxPerKm != geometry.basePxPerKm) {
        _dashed.clear(); // canvas resized: octave scales changed
        _dashedBasePxPerKm = geometry.basePxPerKm;
        _visible = null;
      }
      octave = (math.log(geometry.zoom) / math.ln2).floor().clamp(
        minDashOctave,
        maxDashOctave,
      );
    }

    final cached = _visible;
    if (cached != null &&
        level == _visibleLevel &&
        range == _visibleRange &&
        octave == _visibleOctave) {
      return cached;
    }

    final cells = grid.cellsIn(range);
    final Float32List visible;
    if (dash == null || octave == null) {
      visible = grid.concat(cells, grid.segmentsIn);
    } else {
      final pxPerKm = geometry.basePxPerKm * math.pow(2, octave);
      final perCell = _dashCacheFor(_dashKey(level, octave));
      visible = grid.concat(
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
    _visible = visible;
    _visibleRange = range;
    _visibleOctave = octave;
    _visibleLevel = level;
    return visible;
  }

  /// The mesh from the last [meshFor], and what it was built for.
  LineMesh? _mesh;
  Float32List? _meshSegments;
  int? _meshScaleStep;
  double? _meshDevicePixelRatio;

  /// Scales within the same 1/16 octave share a mesh: line widths then stay
  /// within 2.2 % of nominal (a few hundredths of a pixel), and a zoom
  /// gesture rebuilds fewer meshes.
  static const meshStepsPerOctave = 16;

  /// [segmentsFor] as a mesh in km, casing first.
  LineMesh meshFor(
    RadarGeometry geometry,
    Size canvasSize, {
    double devicePixelRatio = 1,
  }) {
    final segments = segmentsFor(geometry, canvasSize);
    final step = (math.log(geometry.pxPerKm) / math.ln2 * meshStepsPerOctave)
        .round();
    final cached = _mesh;
    if (cached != null &&
        identical(segments, _meshSegments) &&
        step == _meshScaleStep &&
        devicePixelRatio == _meshDevicePixelRatio) {
      return cached;
    }
    // A picture already recorded keeps the vertices it drew.
    cached?.dispose();
    final casing = style.casing;
    _meshSegments = segments;
    _meshScaleStep = step;
    _meshDevicePixelRatio = devicePixelRatio;
    return _mesh = LineMesh.build(
      segments,
      strokes: [
        if (casing != null)
          LineStroke(casing, style.strokeWidth + 2 * style.casingWidth),
        LineStroke(style.color, style.strokeWidth),
      ],
      unitsPerPx: 1 / math.pow(2, step / meshStepsPerOctave),
      devicePixelRatio: devicePixelRatio,
      // Square ends would bleed into dash gaps.
      squareCaps: !isDashedAt(geometry.pxPerKm),
    );
  }

  @override
  void dispose() {
    _disposed = true;
    _mesh?.dispose();
    _mesh = null;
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

/// Packs grid cell indices in `[-32768, 32767]` into one non-negative map key.
///
/// The key fits in 32 bits and is unpacked with unsigned shifts only, so it
/// round-trips identically on the VM (64-bit ints) and on the web, where
/// bitwise operators work on 32-bit values.
int packCell(int ix, int iy) =>
    (((ix + 0x8000) & 0xFFFF) << 16) | ((iy + 0x8000) & 0xFFFF);

/// Column index of a [packCell] key.
int cellColumn(int key) => (key >>> 16) - 0x8000;

/// Row index of a [packCell] key.
int cellRow(int key) => (key & 0xFFFF) - 0x8000;

/// Inclusive rectangle of grid cell indices.
@immutable
class CellRange {
  const CellRange(this.ix0, this.iy0, this.ix1, this.iy1);

  static const empty = CellRange(0, 0, -1, -1);

  final int ix0, iy0, ix1, iy1;

  bool get isEmpty => ix1 < ix0 || iy1 < iy0;
  int get cellCount => isEmpty ? 0 : (ix1 - ix0 + 1) * (iy1 - iy0 + 1);

  bool contains(int ix, int iy) =>
      ix >= ix0 && ix <= ix1 && iy >= iy0 && iy <= iy1;

  @override
  bool operator ==(Object other) =>
      other is CellRange &&
      (isEmpty && other.isEmpty ||
          other.ix0 == ix0 &&
              other.iy0 == iy0 &&
              other.ix1 == ix1 &&
              other.iy1 == iy1);

  @override
  int get hashCode => isEmpty ? 0 : Object.hash(ix0, iy0, ix1, iy1);

  @override
  String toString() =>
      isEmpty ? 'CellRange.empty' : 'CellRange([$ix0, $iy0]..[$ix1, $iy1])';
}

/// Uniform grid of km-space segments, for drawing only what is on screen.
///
/// Built in Rust (`darxen_core`'s `SegmentGrid`): segments are split to at
/// most a cell's length and filed under the cell holding their midpoint, so
/// a query only needs to widen the visible rectangle by half a cell.
class SegmentGrid {
  /// Cell `cells[i]` ([packCell]) holds `coords` from `starts[i]` up to
  /// `starts[i + 1]`: `[x1, y1, x2, y2, …]`, km.
  SegmentGrid({
    required Uint32List cells,
    required Uint32List starts,
    required this.coords,
    required this.cellKm,
  }) : assert(starts.length == cells.length + 1),
       _starts = starts,
       _indexOf = {for (var i = 0; i < cells.length; i++) cells[i]: i},
       bounds = _boundsOf(cells);

  final Uint32List _starts;
  final Map<int, int> _indexOf;

  /// Every segment, cell by cell.
  final Float32List coords;
  final double cellKm;

  /// Smallest cell range holding every populated cell.
  final CellRange bounds;

  static CellRange _boundsOf(Uint32List cells) {
    if (cells.isEmpty) return CellRange.empty;
    var ix0 = cellColumn(cells.first), ix1 = ix0;
    var iy0 = cellRow(cells.first), iy1 = iy0;
    for (final cell in cells) {
      final ix = cellColumn(cell), iy = cellRow(cell);
      ix0 = math.min(ix0, ix);
      ix1 = math.max(ix1, ix);
      iy0 = math.min(iy0, iy);
      iy1 = math.max(iy1, iy);
    }
    return CellRange(ix0, iy0, ix1, iy1);
  }

  static final Float32List _empty = Float32List(0);

  int _cell(double km) => (km / cellKm).floor();

  /// Cells that can hold segments intersecting [km], clipped to [bounds] so
  /// that views larger than the data map to one stable range. None for a
  /// [km] that isn't finite: a view squeezed to 0×0 has no scale, so its
  /// corners project to infinity or NaN (which `floor` can't take).
  CellRange cellRangeFor(Rect km) {
    if (bounds.isEmpty || !km.isFinite) return CellRange.empty;
    final margin = cellKm / 2;
    final range = CellRange(
      math.max(_cell(km.left - margin), bounds.ix0),
      math.max(_cell(km.top - margin), bounds.iy0),
      math.min(_cell(km.right + margin), bounds.ix1),
      math.min(_cell(km.bottom + margin), bounds.iy1),
    );
    return range.isEmpty ? CellRange.empty : range;
  }

  /// Keys of the non-empty cells in [range].
  List<int> cellsIn(CellRange range) {
    if (range.isEmpty) return const [];
    // Querying more cells than exist: just walk the populated ones.
    if (range.cellCount > _indexOf.length) {
      return [
        for (final key in _indexOf.keys)
          if (range.contains(cellColumn(key), cellRow(key))) key,
      ];
    }
    return [
      for (var ix = range.ix0; ix <= range.ix1; ix++)
        for (var iy = range.iy0; iy <= range.iy1; iy++)
          if (_indexOf.containsKey(packCell(ix, iy))) packCell(ix, iy),
    ];
  }

  /// Keys of non-empty cells that can hold segments intersecting [km].
  List<int> cellsOverlapping(Rect km) => cellsIn(cellRangeFor(km));

  /// The (split) segments filed under [cell].
  Float32List segmentsIn(int cell) {
    final i = _indexOf[cell];
    if (i == null) return _empty;
    return Float32List.sublistView(coords, _starts[i], _starts[i + 1]);
  }

  /// Concatenates `buffer(cell)` for every cell in [cells].
  Float32List concat(List<int> cells, Float32List Function(int cell) buffer) {
    if (cells.isEmpty) return _empty;
    if (cells.length == 1) return buffer(cells.single);
    final parts = [for (final c in cells) buffer(c)];
    final out = Float32List(parts.fold(0, (n, p) => n + p.length));
    var offset = 0;
    for (final part in parts) {
      out.setRange(offset, offset + part.length, part);
      offset += part.length;
    }
    return out;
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
      overlay
          .meshFor(geometry, size, devicePixelRatio: devicePixelRatio)
          .draw(canvas);
    }
    canvas.restore();
  }

  @override
  bool shouldRepaint(OverlayPainter oldDelegate) =>
      !identical(oldDelegate.overlays, overlays) ||
      oldDelegate.maxRangeKm != maxRangeKm ||
      oldDelegate.view != view ||
      oldDelegate.devicePixelRatio != devicePixelRatio ||
      oldDelegate.mapOffsetKm != mapOffsetKm;
}
