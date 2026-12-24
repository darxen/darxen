import 'dart:math' as math;
import 'dart:typed_data';

import 'package:darxen/widgets/overlay_painter.dart';
import 'package:darxen/widgets/segment_grid.dart';

/// `darxen_core`'s `SegmentGrid::new` in Dart, for tests without the bridge.
SegmentGrid gridOf(List<double> segments, {double cellKm = 20}) {
  final byCell = <int, List<double>>{};
  for (var i = 0; i + 3 < segments.length; i += 4) {
    final [x1, y1, x2, y2] = segments.sublist(i, i + 4);
    final dx = x2 - x1, dy = y2 - y1;
    final n = math.max(1, (math.sqrt(dx * dx + dy * dy) / cellKm).ceil());
    for (var p = 0; p < n; p++) {
      final mid = (p + 0.5) / n;
      final cell = packCell(
        ((x1 + dx * mid) / cellKm).floor(),
        ((y1 + dy * mid) / cellKm).floor(),
      );
      byCell.putIfAbsent(cell, () => []).addAll([
        x1 + dx * p / n,
        y1 + dy * p / n,
        x1 + dx * (p + 1) / n,
        y1 + dy * (p + 1) / n,
      ]);
    }
  }
  final cells = byCell.keys.toList()..sort();
  final starts = [0], coords = <double>[];
  for (final cell in cells) {
    coords.addAll(byCell[cell]!);
    starts.add(coords.length);
  }
  return SegmentGrid(
    cells: Uint32List.fromList(cells),
    starts: Uint32List.fromList(starts),
    coords: Float32List.fromList(coords),
    cellKm: cellKm,
  );
}

/// An overlay with one full-detail level.
ProjectedOverlay overlayOf(OverlayStyle style, List<double> segments) =>
    ProjectedOverlay.of(style, [gridOf(segments)]);
