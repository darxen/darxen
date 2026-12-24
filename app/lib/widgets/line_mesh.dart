import 'dart:math' as math;
import 'dart:typed_data';
import 'dart:ui' as ui;

/// Line segments as antialiased triangles, drawn in one `drawVertices` call
/// per [maxSegmentsPerBatch] segments.
///
/// `Canvas.drawRawPoints` costs Impeller a stroke of its own per segment:
/// the ~20,000 of a full-radar map view took ~35 ms of raster a frame. As a
/// mesh they are uploaded once per repaint and drawn together.
///
/// Each segment is a strip four vertices wide: opaque across the line's
/// core, fading to transparent over one device pixel at each edge. The
/// fading is in the vertices, so it needs no multisampling. The ends are
/// square, half a width past the end points, to close the joints of a
/// polyline.
class LineMesh {
  LineMesh._(this._strokes);

  /// The batches of each stroke, the bottom one first.
  final List<List<ui.Vertices>> _strokes;

  /// 8 vertices a segment, with 16-bit indices.
  static const maxSegmentsPerBatch = 0x10000 ~/ 8;

  /// The colours come from the vertices.
  static final ui.Paint _paint = ui.Paint();

  /// Strokes `[x1, y1, x2, y2, …]` [segments] once per entry of [strokes],
  /// the first at the bottom.
  ///
  /// [unitsPerPx] is the length of a logical pixel in the segments' units,
  /// [devicePixelRatio] the device pixels in one. [squareCaps] extends the
  /// ends (off for dashes, whose gaps it would fill).
  factory LineMesh.build(
    Float32List segments, {
    required List<LineStroke> strokes,
    required double unitsPerPx,
    double devicePixelRatio = 1,
    bool squareCaps = true,
  }) {
    final count = segments.length ~/ 4;
    final built = <List<ui.Vertices>>[];
    for (final stroke in strokes) {
      final batches = <ui.Vertices>[];
      built.add(batches);
      for (var from = 0; from < count; from += maxSegmentsPerBatch) {
        final to = math.min(count, from + maxSegmentsPerBatch);
        batches.add(
          _batch(
            Float32List.sublistView(segments, from * 4, to * 4),
            StrokeProfile(stroke.widthPx, feather: 1 / devicePixelRatio),
            stroke.color,
            unitsPerPx,
            squareCaps ? stroke.widthPx / 2 : 0,
          ),
        );
      }
    }
    return LineMesh._(built);
  }

  static ui.Vertices _batch(
    Float32List segments,
    StrokeProfile profile,
    ui.Color color,
    double unitsPerPx,
    double capPx,
  ) {
    final n = segments.length ~/ 4;
    final positions = Float32List(n * 16);
    final colors = Int32List(n * 8);
    final indices = Uint16List(n * 18);
    final core = color.withValues(alpha: color.a * profile.opacity).toARGB32();
    final edge = color.withValues(alpha: 0).toARGB32();
    final inner = profile.inner * unitsPerPx;
    final outer = profile.outer * unitsPerPx;
    final cap = capPx * unitsPerPx;
    var p = 0, c = 0, x = 0;
    for (var i = 0; i < n; i++) {
      final x1 = segments[4 * i], y1 = segments[4 * i + 1];
      final x2 = segments[4 * i + 2], y2 = segments[4 * i + 3];
      final dx = x2 - x1, dy = y2 - y1;
      final length = math.sqrt(dx * dx + dy * dy);
      // A point still gets its cap: a dot.
      final ux = length == 0 ? 1.0 : dx / length;
      final uy = length == 0 ? 0.0 : dy / length;
      final ax = x1 - ux * cap, ay = y1 - uy * cap;
      final bx = x2 + ux * cap, by = y2 + uy * cap;
      final v = 8 * i;
      // Across the line at each end: outer, inner, −inner, −outer.
      for (var side = 0; side < 4; side++) {
        final d = switch (side) {
          0 => outer,
          1 => inner,
          2 => -inner,
          _ => -outer,
        };
        positions
          ..[p++] = ax - uy * d
          ..[p++] = ay + ux * d
          ..[p++] = bx - uy * d
          ..[p++] = by + ux * d;
        final argb = side == 0 || side == 3 ? edge : core;
        colors
          ..[c++] = argb
          ..[c++] = argb;
      }
      for (var strip = 0; strip < 3; strip++) {
        final a = v + 2 * strip;
        indices
          ..[x++] = a
          ..[x++] = a + 1
          ..[x++] = a + 2
          ..[x++] = a + 1
          ..[x++] = a + 3
          ..[x++] = a + 2;
      }
    }
    return ui.Vertices.raw(
      ui.VertexMode.triangles,
      positions,
      colors: colors,
      indices: indices,
    );
  }

  /// Draws stroke [stroke] in the canvas's current coordinates. Meshes that
  /// make up one layer draw stroke by stroke, so that no outline covers a
  /// neighbour's line.
  void draw(ui.Canvas canvas, int stroke) {
    for (final batch in _strokes[stroke]) {
      // `dst`: the vertex colours alone, not blended with the paint's.
      canvas.drawVertices(batch, ui.BlendMode.dst, _paint);
    }
  }

  void dispose() {
    for (final batches in _strokes) {
      for (final batch in batches) {
        batch.dispose();
      }
      batches.clear();
    }
  }
}

/// One stroke of a [LineMesh].
class LineStroke {
  const LineStroke(this.color, this.widthPx);

  final ui.Color color;

  /// Logical pixels.
  final double widthPx;
}

/// How opaque a line [width] wide is across itself: [opacity] within
/// [inner] of its centre, falling to nothing at [outer], over a [feather]
/// (one device pixel). The area under it is always [width], so a line
/// thinner than a pixel gets fainter rather than wider.
class StrokeProfile {
  StrokeProfile(double width, {required double feather})
    : inner = math.max(0, (width - feather) / 2),
      outer = (width + feather) / 2,
      opacity = math.min(1, 2 * width / (width + feather));

  final double inner;
  final double outer;
  final double opacity;
}
