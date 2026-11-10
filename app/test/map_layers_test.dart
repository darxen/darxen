import 'dart:math' as math;
import 'dart:typed_data';

import 'package:darxen/src/rust/api/overlay.dart';
import 'package:darxen/widgets/city_painter.dart';
import 'package:darxen/widgets/overlay_painter.dart';
import 'package:darxen/widgets/radar_geometry.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';

Matrix4 view(double scale, double tx, double ty) =>
    Matrix4.translationValues(tx, ty, 0)..multiply(Matrix4.diagonal3Values(scale, scale, 1));

/// 400 × 400 canvas, 200 km range → 1 px/km at zoom 1, radar at (200, 200).
RadarGeometry geometryAt(double zoom) =>
    RadarGeometry.fromView(const Size(400, 400), 200, view(zoom, 200 - 200 * zoom, 200 - 200 * zoom));

CityPoint city(String name, int population, double x, double y) =>
    CityPoint(name: name, dxKm: x, dyKm: y, population: population);

double totalLength(Float32List s) {
  var sum = 0.0;
  for (var i = 0; i < s.length; i += 4) {
    sum += math.sqrt(math.pow(s[i + 2] - s[i], 2) + math.pow(s[i + 3] - s[i + 1], 2));
  }
  return sum;
}

void main() {
  group('dashSegments', () {
    test('splits a segment into on/off runs', () {
      final dashed = dashSegments(Float32List.fromList([0, 0, 10, 0]), 2, 1);
      // on [0,2] [3,5] [6,8] [9,10]
      expect(dashed, Float32List.fromList([0, 0, 2, 0, 3, 0, 5, 0, 6, 0, 8, 0, 9, 0, 10, 0]));
    });

    test('phase carries across a joined polyline vertex', () {
      // 3 + 3 units with on=2/off=2: the first segment draws 0–2 and is 1 unit
      // into the gap at the vertex; the second finishes that gap (1 more unit)
      // and then draws from y=1 to y=3. A restarted phase would draw y=0–2.
      final dashed = dashSegments(Float32List.fromList([0, 0, 3, 0, 3, 0, 3, 3]), 2, 2);
      expect(dashed, Float32List.fromList([0, 0, 2, 0, 3, 1, 3, 3]));
    });

    test('phase restarts on a disconnected segment', () {
      final dashed = dashSegments(Float32List.fromList([0, 0, 3, 0, 10, 0, 13, 0]), 2, 2);
      expect(dashed, Float32List.fromList([0, 0, 2, 0, 10, 0, 12, 0]));
    });

    test('drawn length is on/(on+off) of the total', () {
      final rng = math.Random(7);
      final segs = Float32List.fromList([
        for (var i = 0; i < 200; i++) ...[0, i * 1.0, rng.nextDouble() * 100, i * 1.0],
      ]);
      final ratio = totalLength(dashSegments(segs, 3, 1)) / totalLength(segs);
      expect(ratio, closeTo(0.75, 0.03));
    });

    test('dashes stay within 1-2x nominal on-screen length across zoom', () {
      final overlay = ProjectedOverlay(
        const OverlayStyle(asset: 'x', color: Color(0xFFFFFFFF), dash: DashPattern(4, 4)),
        Float32List.fromList([0, 0, 0, 150]),
      );
      for (final zoom in [1.0, 1.5, 2.0, 3.9, 8.0, 50.0]) {
        // Centre the view on the line's midpoint so it is on screen.
        final g = RadarGeometry.fromView(
          const Size(400, 400),
          200,
          view(zoom, 200 - zoom * 200, 200 - zoom * (200 - 75)),
        );
        final s = overlay.segmentsFor(g, const Size(400, 400));
        expect(s, isNotEmpty, reason: 'zoom $zoom');
        final firstDashPx = (s[3] - s[1]) * g.pxPerKm;
        expect(firstDashPx, inInclusiveRange(4.0 - 1e-6, 8.0 + 1e-6), reason: 'zoom $zoom');
      }
    });
  });

  group('SegmentGrid', () {
    test('returns only cells near the visible area', () {
      final grid = SegmentGrid(Float32List.fromList([
        0, 0, 1, 1, // near the radar
        300, 300, 301, 301, // far north-east
      ]));
      final near = grid.concat(grid.cellsOverlapping(const Rect.fromLTRB(-5, -5, 5, 5)), grid.segmentsIn);
      expect(near, Float32List.fromList([0, 0, 1, 1]));
    });

    test('long segments are split so a crossing is never missed', () {
      // 400 km east-west line whose endpoints are far outside a 10 km window.
      final grid = SegmentGrid(Float32List.fromList([-200, 3, 200, 3]));
      final visible = grid.concat(grid.cellsOverlapping(const Rect.fromLTRB(-5, -5, 5, 5)), grid.segmentsIn);
      expect(visible, isNotEmpty);
      var crossesWindow = false;
      for (var i = 0; i < visible.length; i += 4) {
        if (math.min(visible[i], visible[i + 2]) <= 5 && math.max(visible[i], visible[i + 2]) >= -5) {
          crossesWindow = true;
        }
      }
      expect(crossesWindow, isTrue);
      final all = grid.concat(grid.cellsOverlapping(const Rect.fromLTRB(-1000, -1000, 1000, 1000)), grid.segmentsIn);
      expect(totalLength(all), closeTo(400, 1e-3), reason: 'splitting preserves geometry');
    });

    test('cell keys round-trip in every quadrant without a sign bit', () {
      for (final (ix, iy) in [(0, 0), (1, 0), (40, -3), (-40, 3), (-1, -1), (32767, -32768)]) {
        final key = packCell(ix, iy);
        expect(key, inInclusiveRange(0, 0xFFFFFFFF), reason: '($ix, $iy)');
        expect((cellColumn(key), cellRow(key)), (ix, iy));
      }
    });

    test('eastern (positive column) cells are found by both query paths', () {
      // One short segment in each quadrant, 200 km out.
      final grid = SegmentGrid(Float32List.fromList([
        200, 200, 201, 201, // NE: column +10
        200, -200, 201, -201, // SE
        -200, 200, -201, 201, // NW
        -200, -200, -201, -201, // SW
      ]));
      Set<(int, int)> cells(Rect km) =>
          {for (final k in grid.cellsOverlapping(km)) (cellColumn(k), cellRow(k))};

      // A window around the east side alone (grid enumeration path).
      expect(cells(const Rect.fromLTRB(190, 190, 210, 210)), {(10, 10)});
      expect(cells(const Rect.fromLTRB(190, -210, 210, -190)), {(10, -11)});
      // A window covering everything (populated-cell walk path).
      expect(cells(const Rect.fromLTRB(-1000, -1000, 1000, 1000)),
          {(10, 10), (10, -11), (-11, 10), (-11, -11)});
      final east = grid.concat(grid.cellsOverlapping(const Rect.fromLTRB(150, -250, 250, 250)), grid.segmentsIn);
      expect(east.length, 8, reason: 'both eastern segments, no western ones');
      expect([for (var i = 0; i < east.length; i += 2) east[i]].every((x) => x > 0), isTrue);
    });

    test('views larger than the data clip to one stable cell range', () {
      final grid = SegmentGrid(Float32List.fromList([-100, -100, 100, 100]));
      expect(grid.cellRangeFor(const Rect.fromLTRB(-900, -900, 900, 900)),
          grid.cellRangeFor(const Rect.fromLTRB(-950, -870, 880, 940)));
      expect(grid.cellRangeFor(const Rect.fromLTRB(500, 500, 600, 600)).isEmpty, isTrue);
    });
  });

  group('ProjectedOverlay per-frame caching', () {
    final segments = Float32List.fromList([for (var i = -150; i < 150; i += 10) ...[i.toDouble(), 0, i + 10.0, 0]]);

    test('repaints with an unchanged view reuse the same buffer', () {
      final overlay = ProjectedOverlay(const OverlayStyle(asset: 'x', color: Color(0xFFFFFFFF)), segments);
      final a = overlay.segmentsFor(geometryAt(1), const Size(400, 400));
      // A sub-cell pan keeps the visible cell range: no new buffer.
      final panned = RadarGeometry.fromView(const Size(400, 400), 200, view(1, 3, -2));
      expect(identical(overlay.segmentsFor(panned, const Size(400, 400)), a), isTrue);
      // Zooming in to a few cells builds a smaller one.
      final zoomed = overlay.segmentsFor(geometryAt(8), const Size(400, 400));
      expect(identical(zoomed, a), isFalse);
      expect(zoomed.length, lessThan(a.length));
    });

    test('dash cache keeps only the two most recent octaves', () {
      final overlay = ProjectedOverlay(
        const OverlayStyle(asset: 'x', color: Color(0xFFFFFFFF), dash: DashPattern(4, 3)),
        segments,
      );
      for (final zoom in [1.0, 2.0, 4.0, 8.0, 4.0]) {
        overlay.segmentsFor(geometryAt(zoom), const Size(400, 400));
      }
      expect(overlay.cachedDashOctaves, [3, 2], reason: 'LRU order: 8x, then 4x');
    });
  });

  test('Float32Builder grows without losing data', () {
    final b = Float32Builder(4);
    for (var i = 0; i < 100; i++) {
      b.add4(i * 1.0, i + 0.5, -i * 1.0, 7);
    }
    final out = b.build();
    expect(out.length, 400);
    expect(out.sublist(396), Float32List.fromList([99, 99.5, -99, 7]));
  });

  group('city LOD and decluttering', () {
    final cities = [
      city('Big', 800000, -50, 0),
      city('Mid', 120000, 50, 0),
      city('Town', 9000, 0, -50),
    ];
    const label = Size(40, 12);

    List<String> shown(double zoom) => placeCities(
          cities: cities,
          geometry: geometryAt(zoom),
          canvasSize: const Size(400, 400),
          labelSize: (_) => label,
        ).map((p) => cities[p.index].name).toList();

    test('population thresholds follow zoom', () {
      expect(minimumPopulationForZoom(1), 250000);
      expect(minimumPopulationForZoom(2.99), 250000);
      expect(minimumPopulationForZoom(3), 50000);
      expect(minimumPopulationForZoom(10), 50000);
      expect(minimumPopulationForZoom(10.01), -1);
      expect(shown(1), ['Big']);
    });

    test('cities off the canvas are skipped', () {
      // At 4x about the radar, ±50 km is ±200 px: Big lands at x=0, Mid at
      // x=400 (just outside a [0, 400) canvas).
      expect(shown(4), ['Big']);
      final g = RadarGeometry.fromView(const Size(400, 400), 200, view(4, -600, -600));
      expect(g.kmToScreen(-50, 0), const Offset(0, 200));
    });

    test('all cities above 10x when on screen', () {
      final g = RadarGeometry.fromView(const Size(400, 400), 200, view(11, 200 - 11 * 200, 200 - 11 * 200 - 400));
      final placed = placeCities(
        cities: cities,
        geometry: g,
        canvasSize: const Size(400, 400),
        labelSize: (_) => label,
      );
      expect(placed.map((p) => cities[p.index].name), ['Town']);
    });

    test('overlapping labels keep the marker but drop the text', () {
      final crowded = [
        city('Alpha', 900000, 0, 0),
        city('Beta', 800000, 10, 2), // label would overlap Alpha's
        city('Gamma', 700000, 0, 60), // far enough to label
      ];
      final placed = placeCities(
        cities: crowded,
        geometry: geometryAt(1),
        canvasSize: const Size(400, 400),
        labelSize: (_) => label,
      );
      expect(placed.length, 3, reason: 'every marker is kept');
      expect(placed.map((p) => p.label != null), [true, false, true]);
      final boxes = placed.map((p) => p.label).whereType<Rect>().toList();
      expect(boxes[0].overlaps(boxes[1]), isFalse);
      expect(boxes[0].left, placed[0].marker.dx + 4, reason: 'label sits right of the marker');
      expect(boxes[0].center.dy, placed[0].marker.dy, reason: 'vertically centred');
    });

    test('larger cities win label space regardless of list position in space', () {
      final placed = placeCities(
        cities: [city('Large', 900000, 10, 0), city('Small', 800000, 0, 0)],
        geometry: geometryAt(1),
        canvasSize: const Size(400, 400),
        labelSize: (_) => const Size(60, 12),
      );
      expect(placed.map((p) => p.label != null), [true, false]);
    });
  });

  test('RadarGeometry exposes zoom and base scale', () {
    final g = geometryAt(6);
    expect(g.zoom, 6);
    expect(g.basePxPerKm, closeTo(1.0, 1e-12));
    expect(g.pxPerKm, closeTo(6.0, 1e-12));
  });
}
