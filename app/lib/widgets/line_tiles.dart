import 'package:flutter/foundation.dart';
import 'package:flutter/scheduler.dart';

import 'line_mesh.dart';
import 'segment_grid.dart';

/// Builds the mesh of the grid cells in [cells] but not in [except].
typedef BuildCells = LineMesh Function(CellRange cells, CellRange except);

/// The meshes of one map layer, kept while the view pans.
///
/// The first view at a scale gets one mesh of just the cells it shows. Most
/// scales are of a zoom under way and gone the next frame, so building more
/// would be wasted. Once the view pans out of that mesh, square tiles of
/// cells are added around it. Tiles leave out the first mesh's cells, so no
/// line is drawn twice. Most are built between frames, just before they come
/// into view ([buildAhead]).
///
/// At another scale, or anything else the meshes depend on, it all starts
/// over.
class LineTiles {
  /// Tiles are the smallest power of two cells wide that makes them this many
  /// pixels, up to [maxTileCells]: few enough to draw, and each quick to
  /// build.
  static const minTilePx = 256.0;
  static const maxTileCells = 16;

  /// What the meshes held were built for.
  Object? _builtFor;

  LineMesh? _first;
  CellRange _firstCells = CellRange.empty;

  /// By [packCell] of the tile's column and row.
  final Map<int, LineMesh> _tiles = {};

  /// Builds one missing tile in view or next to it; false when none is.
  /// `null` until the view is shown again at the same scale, as in a pan.
  bool Function()? _buildNext;

  @visibleForTesting
  int get tileCount => _tiles.length;

  /// Meshes that hold every cell in [visible], building those missing.
  ///
  /// The ones held are used again as long as [builtFor] stays equal: it
  /// stands for all that [build] depends on besides the cells. [cellPx] is a
  /// cell's size on screen.
  List<LineMesh> show(
    CellRange visible, {
    required double cellPx,
    required Object builtFor,
    required BuildCells build,
  }) {
    if (builtFor != _builtFor) {
      clear();
      _builtFor = builtFor;
      _firstCells = visible;
      _first = build(visible, CellRange.empty);
      return [_first!];
    }

    var side = 1;
    while (side < maxTileCells && side * cellPx < minTilePx) {
      side *= 2;
    }
    final shown = visible.tiles(side);
    _dropFarFrom(shown);
    LineMesh tile(int key) => _tiles[key] ??= build(
      CellRange.ofTile(cellColumn(key), cellRow(key), side),
      _firstCells,
    );
    _buildNext = () {
      // Those in view reach beyond it, so they come first.
      for (final key in shown.keys.followedBy(shown.grown(1).keys)) {
        if (_tiles.containsKey(key)) continue;
        tile(key);
        return true;
      }
      return false;
    };
    return [
      _first!,
      if (!_firstCells.containsAll(visible)) ...shown.keys.map(tile),
    ];
  }

  /// How long a frame may spend on tiles for later ones: about a quarter of
  /// one at 90 Hz. The last tile started may run over.
  static const _aheadBudget = Duration(microseconds: 2500);

  /// Once the frame being painted is on its way, builds some of the tiles
  /// that the pans of [layers] will show next. Else they would all fall in
  /// the frame that leaves the first mesh.
  static void buildAhead(List<LineTiles> layers) {
    if (layers.every((layer) => layer._buildNext == null)) return;
    SchedulerBinding.instance.addPostFrameCallback((_) {
      final watch = Stopwatch()..start();
      for (final layer in layers) {
        while (watch.elapsed < _aheadBudget &&
            (layer._buildNext?.call() ?? false)) {}
      }
    });
  }

  /// Drops tiles more than two away from [shown], so that a long pan doesn't
  /// pile them up.
  void _dropFarFrom(CellRange shown) {
    final near = shown.grown(2);
    _tiles.removeWhere((key, mesh) {
      if (near.contains(cellColumn(key), cellRow(key))) return false;
      mesh.dispose();
      return true;
    });
  }

  /// Drops every mesh. A picture already recorded keeps what it drew.
  void clear() {
    _builtFor = null;
    _buildNext = null;
    _first?.dispose();
    _first = null;
    _firstCells = CellRange.empty;
    for (final mesh in _tiles.values) {
      mesh.dispose();
    }
    _tiles.clear();
  }
}
