import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart';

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
  });

  /// Asset key of the `.shp` file, e.g. `assets/shapefiles/states.shp`.
  final String asset;
  final Color color;

  /// Stroke width in logical pixels, independent of zoom.
  final double strokeWidth;

  /// Dash pattern in logical pixels; `null` draws solid lines.
  final DashPattern? dash;

  @override
  bool operator ==(Object other) =>
      other is OverlayStyle &&
      other.asset == asset &&
      other.color == color &&
      other.strokeWidth == strokeWidth &&
      other.dash == dash;

  @override
  int get hashCode => Object.hash(asset, color, strokeWidth, dash);
}

/// An overlay projected around one radar site.
///
/// Segments are bucketed into a [SegmentGrid] once, so each frame strokes only
/// the cells near the visible area: at high zoom that is a few kilometres of
/// lines instead of everything within range. Dashed styles are dashed lazily
/// per cell and zoom octave.
class ProjectedOverlay {
  ProjectedOverlay(this.style, this.segments) : grid = SegmentGrid(segments);

  final OverlayStyle style;

  /// `[x1, y1, x2, y2, …]` in km from the radar; x east, y north.
  final Float32List segments;

  /// [segments] bucketed by location.
  final SegmentGrid grid;

  /// Dashed cells per zoom octave: octave → cell key → dashes.
  final Map<int, Map<int, Float32List>> _dashed = {};
  double? _dashedBasePxPerKm;

  /// Coarsest and finest zoom octaves that get their own dash lengths. Beyond
  /// the finest, dashes grow with zoom, which bounds work per cell.
  static const int minDashOctave = -1;
  static const int maxDashOctave = 6;

  /// The segments to stroke for a [canvasSize] canvas under [geometry]: those
  /// in grid cells overlapping the visible area, dashed for the current zoom
  /// octave when the style is dashed (dashes stay within 1–2× of nominal
  /// on-screen length).
  Float32List segmentsFor(RadarGeometry geometry, Size canvasSize) {
    final (x0, y0) = geometry.screenToKm(Offset.zero);
    final (x1, y1) = geometry.screenToKm(canvasSize.bottomRight(Offset.zero));
    final visibleKm = Rect.fromLTRB(
      math.min(x0, x1),
      math.min(y0, y1),
      math.max(x0, x1),
      math.max(y0, y1),
    );
    final cells = grid.cellsOverlapping(visibleKm);

    final dash = style.dash;
    if (dash == null) return grid.concat(cells, grid.segmentsIn);

    if (_dashedBasePxPerKm != geometry.basePxPerKm) {
      _dashed.clear(); // canvas resized: octave scales changed
      _dashedBasePxPerKm = geometry.basePxPerKm;
    }
    final octave = (math.log(geometry.zoom) / math.ln2)
        .floor()
        .clamp(minDashOctave, maxDashOctave);
    final pxPerKm = geometry.basePxPerKm * math.pow(2, octave);
    final perCell = _dashed.putIfAbsent(octave, () => {});
    return grid.concat(
      cells,
      (cell) => perCell.putIfAbsent(
        cell,
        () => dashSegments(grid.segmentsIn(cell), dash.onPx / pxPerKm, dash.offPx / pxPerKm),
      ),
    );
  }

  /// Projects [style]'s asset in Rust around the given site. The asset itself
  /// crosses FFI only the first time (see [MapSources]).
  static Future<ProjectedOverlay> load(
    OverlayStyle style, {
    required double siteLat,
    required double siteLon,
    required double maxRangeKm,
    AssetBundle? bundle,
  }) async {
    final source = await MapSources.lines(style.asset, bundle: bundle);
    final lines = await source.projectLines(
      siteLat: siteLat,
      siteLon: siteLon,
      maxRangeKm: maxRangeKm,
    );
    return ProjectedOverlay(style, lines.segments);
  }
}

/// Uniform grid of km-space segments, for drawing only what is on screen.
///
/// Segments longer than a cell are split into pieces of at most one cell
/// (same geometry), then each piece is filed under the cell holding its
/// midpoint. Every point of a piece is therefore within half a cell of that
/// cell, so a query only needs to widen the visible rectangle by half a cell.
class SegmentGrid {
  SegmentGrid(Float32List segments, {this.cellKm = 20.0}) {
    final buckets = <int, List<double>>{};
    for (var i = 0; i + 3 < segments.length; i += 4) {
      final x1 = segments[i], y1 = segments[i + 1];
      final x2 = segments[i + 2], y2 = segments[i + 3];
      final length = math.sqrt((x2 - x1) * (x2 - x1) + (y2 - y1) * (y2 - y1));
      final pieces = math.max(1, (length / cellKm).ceil());
      for (var p = 0; p < pieces; p++) {
        final ax = x1 + (x2 - x1) * p / pieces, ay = y1 + (y2 - y1) * p / pieces;
        final bx = x1 + (x2 - x1) * (p + 1) / pieces, by = y1 + (y2 - y1) * (p + 1) / pieces;
        final key = _key(_cell((ax + bx) / 2), _cell((ay + by) / 2));
        (buckets[key] ??= []).addAll([ax, ay, bx, by]);
      }
    }
    for (final MapEntry(:key, :value) in buckets.entries) {
      _cells[key] = Float32List.fromList(value);
    }
  }

  final double cellKm;
  final Map<int, Float32List> _cells = {};
  static final Float32List _empty = Float32List(0);

  int _cell(double km) => (km / cellKm).floor();
  static int _key(int ix, int iy) => ((ix + 0x8000) << 16) | (iy + 0x8000);

  /// Keys of non-empty cells that can hold segments intersecting [km].
  List<int> cellsOverlapping(Rect km) {
    final margin = cellKm / 2;
    final ix0 = _cell(km.left - margin), ix1 = _cell(km.right + margin);
    final iy0 = _cell(km.top - margin), iy1 = _cell(km.bottom + margin);
    // Querying more cells than exist: just walk the populated ones.
    if ((ix1 - ix0 + 1) * (iy1 - iy0 + 1) > _cells.length) {
      return [
        for (final key in _cells.keys)
          if (_inRange(key >> 16, ix0, ix1) && _inRange(key & 0xFFFF, iy0, iy1)) key,
      ];
    }
    return [
      for (var ix = ix0; ix <= ix1; ix++)
        for (var iy = iy0; iy <= iy1; iy++)
          if (_cells.containsKey(_key(ix, iy))) _key(ix, iy),
    ];
  }

  static bool _inRange(int biased, int lo, int hi) => biased - 0x8000 >= lo && biased - 0x8000 <= hi;

  /// The (split) segments filed under [cell].
  Float32List segmentsIn(int cell) => _cells[cell] ?? _empty;

  /// Concatenates `buffer(cell)` for every cell in [cells].
  Float32List concat(List<int> cells, Float32List Function(int cell) buffer) {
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

/// Splits independent `[x1, y1, x2, y2, …]` segments into dashes of [on]
/// length separated by [off] gaps (same units as the coordinates).
///
/// When a segment starts where the previous one ended, the dash phase carries
/// over, so polylines dash continuously through their vertices.
Float32List dashSegments(Float32List segments, double on, double off) {
  assert(on > 0 && off > 0);
  final period = on + off;
  final out = <double>[];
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
        out
          ..add(x1 + ux * t)
          ..add(y1 + uy * t)
          ..add(x1 + ux * (t + step))
          ..add(y1 + uy * (t + step));
      }
      t += step;
      phase += step;
      if (phase >= period) phase -= period;
    }
  }
  return Float32List.fromList(out);
}

/// Strokes km-space line segments over the radar.
///
/// The km → pixel transform comes from [RadarGeometry], the same mapping that
/// feeds the radar shader, and is applied to the canvas, so the segment
/// buffers go to the GPU untouched in one `drawRawPoints` call per layer.
/// Stroke widths are divided by the current scale, so lines keep a constant
/// on-screen width at every zoom.
class OverlayPainter extends CustomPainter {
  OverlayPainter({required this.overlays, required this.maxRangeKm, this.view})
      : super(repaint: view);

  final List<ProjectedOverlay> overlays;
  final double maxRangeKm;
  final ValueListenable<Matrix4>? view;

  @override
  void paint(Canvas canvas, Size size) {
    final geometry =
        RadarGeometry.fromView(size, maxRangeKm, view?.value ?? Matrix4.identity());
    final pxPerKm = geometry.pxPerKm;

    canvas.save();
    canvas.clipRect(Offset.zero & size);
    canvas.clipPath(
      Path()..addOval(Rect.fromCircle(center: geometry.origin, radius: geometry.rangeRadiusPx)),
    );
    geometry.applyKmTransform(canvas);

    for (final overlay in overlays) {
      final dashed = overlay.style.dash != null;
      final paint = Paint()
        ..color = overlay.style.color
        ..style = PaintingStyle.stroke
        // The canvas scale also scales strokes; divide it back out.
        ..strokeWidth = overlay.style.strokeWidth / pxPerKm
        // Round caps would bleed into dash gaps.
        ..strokeCap = dashed ? StrokeCap.butt : StrokeCap.round
        ..isAntiAlias = true;
      canvas.drawRawPoints(ui.PointMode.lines, overlay.segmentsFor(geometry, size), paint);
    }
    canvas.restore();
  }

  @override
  bool shouldRepaint(OverlayPainter oldDelegate) =>
      !identical(oldDelegate.overlays, overlays) ||
      oldDelegate.maxRangeKm != maxRangeKm ||
      oldDelegate.view != view;
}
