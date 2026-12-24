import 'dart:math' as math;
import 'dart:typed_data';

import 'package:flutter/foundation.dart';
import 'package:flutter/painting.dart';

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

  bool containsAll(CellRange other) =>
      other.isEmpty ||
      contains(other.ix0, other.iy0) && contains(other.ix1, other.iy1);

  /// The cells of tile ([ix], [iy]), where tiles are [side] cells wide.
  CellRange.ofTile(int ix, int iy, int side)
    : this(ix * side, iy * side, (ix + 1) * side - 1, (iy + 1) * side - 1);

  /// The tiles, [side] cells wide, that hold these.
  CellRange tiles(int side) => isEmpty
      ? empty
      : CellRange(
          (ix0 / side).floor(),
          (iy0 / side).floor(),
          (ix1 / side).floor(),
          (iy1 / side).floor(),
        );

  /// The [packCell] key of each.
  Iterable<int> get keys => [
    for (var ix = ix0; ix <= ix1; ix++)
      for (var iy = iy0; iy <= iy1; iy++) packCell(ix, iy),
  ];

  /// With [cells] more on each side.
  CellRange grown(int cells) => isEmpty
      ? empty
      : CellRange(ix0 - cells, iy0 - cells, ix1 + cells, iy1 + cells);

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

  /// No segments.
  static final Float32List none = Float32List(0);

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
    if (i == null) return none;
    return Float32List.sublistView(coords, _starts[i], _starts[i + 1]);
  }

  /// Concatenates `buffer(cell)` for every cell in [cells].
  Float32List concat(List<int> cells, Float32List Function(int cell) buffer) {
    if (cells.isEmpty) return none;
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
