import 'dart:async';
import 'dart:math' as math;
import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:darxen/src/rust/api/overlay.dart';
import 'package:darxen/widgets/city_painter.dart';
import 'package:darxen/widgets/line_mesh.dart';
import 'package:darxen/widgets/line_tiles.dart';
import 'package:darxen/widgets/overlay_painter.dart';
import 'package:darxen/widgets/radar_geometry.dart';
import 'package:darxen/widgets/radar_view.dart';
import 'package:darxen/widgets/radar_viewport.dart';
import 'package:darxen/widgets/segment_grid.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';

import 'radar_info_overlay_test.dart' show mockFrame;
import 'segment_grids.dart';

Matrix4 view(double scale, double tx, double ty) =>
    Matrix4.translationValues(tx, ty, 0)
      ..multiply(Matrix4.diagonal3Values(scale, scale, 1));

/// 400 × 400 canvas, 200 km range → 1 px/km at zoom 1, radar at (200, 200).
RadarGeometry geometryAt(double zoom) => RadarGeometry.fromView(
  const Size(400, 400),
  200,
  view(zoom, 200 - 200 * zoom, 200 - 200 * zoom),
);

CityPoint city(String name, int population, double x, double y) =>
    CityPoint(name: name, dxKm: x, dyKm: y, population: population);

/// Records `drawRawPoints` calls; every other canvas call is a no-op.
class RecordingCanvas implements Canvas {
  int meshes = 0;

  @override
  void drawVertices(ui.Vertices vertices, BlendMode blendMode, Paint paint) =>
      meshes++;

  @override
  dynamic noSuchMethod(Invocation invocation) => null;
}

double totalLength(Float32List s) {
  var sum = 0.0;
  for (var i = 0; i < s.length; i += 4) {
    sum += math.sqrt(
      math.pow(s[i + 2] - s[i], 2) + math.pow(s[i + 3] - s[i + 1], 2),
    );
  }
  return sum;
}

void main() {
  group('dashSegments', () {
    test('splits a segment into on/off runs', () {
      final dashed = dashSegments(Float32List.fromList([0, 0, 10, 0]), 2, 1);
      // on [0,2] [3,5] [6,8] [9,10]
      expect(
        dashed,
        Float32List.fromList([0, 0, 2, 0, 3, 0, 5, 0, 6, 0, 8, 0, 9, 0, 10, 0]),
      );
    });

    test('phase carries across a joined polyline vertex', () {
      // 3 + 3 units with on=2/off=2: the first segment draws 0–2 and is 1 unit
      // into the gap at the vertex; the second finishes that gap (1 more unit)
      // and then draws from y=1 to y=3. A restarted phase would draw y=0–2.
      final dashed = dashSegments(
        Float32List.fromList([0, 0, 3, 0, 3, 0, 3, 3]),
        2,
        2,
      );
      expect(dashed, Float32List.fromList([0, 0, 2, 0, 3, 1, 3, 3]));
    });

    test('phase restarts on a disconnected segment', () {
      final dashed = dashSegments(
        Float32List.fromList([0, 0, 3, 0, 10, 0, 13, 0]),
        2,
        2,
      );
      expect(dashed, Float32List.fromList([0, 0, 2, 0, 10, 0, 12, 0]));
    });

    test('drawn length is on/(on+off) of the total', () {
      final rng = math.Random(7);
      final segs = Float32List.fromList([
        for (var i = 0; i < 200; i++) ...[
          0,
          i * 1.0,
          rng.nextDouble() * 100,
          i * 1.0,
        ],
      ]);
      final ratio = totalLength(dashSegments(segs, 3, 1)) / totalLength(segs);
      expect(ratio, closeTo(0.75, 0.03));
    });

    test('dashes stay within 1-2x nominal on-screen length across zoom', () {
      final overlay = overlayOf(
        const OverlayStyle(
          asset: 'x',
          color: Color(0xFFFFFFFF),
          dash: DashPattern(4, 4),
        ),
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
        expect(
          firstDashPx,
          inInclusiveRange(4.0 - 1e-6, 8.0 + 1e-6),
          reason: 'zoom $zoom',
        );
      }
    });
  });

  group('SegmentGrid', () {
    test('returns only cells near the visible area', () {
      final grid = gridOf(([
        0, 0, 1, 1, // near the radar
        300, 300, 301, 301, // far north-east
      ]));
      final near = grid.concat(
        grid.cellsOverlapping(const Rect.fromLTRB(-5, -5, 5, 5)),
        grid.segmentsIn,
      );
      expect(near, Float32List.fromList([0, 0, 1, 1]));
    });

    test('a view with no scale (0×0) shows no cells, rather than throwing', () {
      final grid = gridOf(([0, 0, 1, 1]));
      const nan = double.nan;
      expect(
        grid.cellRangeFor(const Rect.fromLTRB(nan, nan, nan, nan)),
        CellRange.empty,
      );
      expect(
        grid.cellRangeFor(
          const Rect.fromLTRB(double.negativeInfinity, -5, double.infinity, 5),
        ),
        CellRange.empty,
      );
      expect(
        grid.cellsOverlapping(const Rect.fromLTRB(-5, -5, 5, 5)),
        isNotEmpty,
      );
    });

    test('long segments are split so a crossing is never missed', () {
      // 400 km east-west line whose endpoints are far outside a 10 km window.
      final grid = gridOf(([-200, 3, 200, 3]));
      final visible = grid.concat(
        grid.cellsOverlapping(const Rect.fromLTRB(-5, -5, 5, 5)),
        grid.segmentsIn,
      );
      expect(visible, isNotEmpty);
      var crossesWindow = false;
      for (var i = 0; i < visible.length; i += 4) {
        if (math.min(visible[i], visible[i + 2]) <= 5 &&
            math.max(visible[i], visible[i + 2]) >= -5) {
          crossesWindow = true;
        }
      }
      expect(crossesWindow, isTrue);
      final all = grid.concat(
        grid.cellsOverlapping(const Rect.fromLTRB(-1000, -1000, 1000, 1000)),
        grid.segmentsIn,
      );
      expect(
        totalLength(all),
        closeTo(400, 1e-3),
        reason: 'splitting preserves geometry',
      );
    });

    test('cell keys round-trip in every quadrant without a sign bit', () {
      for (final (ix, iy) in [
        (0, 0),
        (1, 0),
        (40, -3),
        (-40, 3),
        (-1, -1),
        (32767, -32768),
      ]) {
        final key = packCell(ix, iy);
        expect(key, inInclusiveRange(0, 0xFFFFFFFF), reason: '($ix, $iy)');
        expect((cellColumn(key), cellRow(key)), (ix, iy));
      }
    });

    test('eastern (positive column) cells are found by both query paths', () {
      // One short segment in each quadrant, 200 km out.
      final grid = gridOf(([
        200, 200, 201, 201, // NE: column +10
        200, -200, 201, -201, // SE
        -200, 200, -201, 201, // NW
        -200, -200, -201, -201, // SW
      ]));
      Set<(int, int)> cells(Rect km) => {
        for (final k in grid.cellsOverlapping(km)) (cellColumn(k), cellRow(k)),
      };

      // A window around the east side alone (grid enumeration path).
      expect(cells(const Rect.fromLTRB(190, 190, 210, 210)), {(10, 10)});
      expect(cells(const Rect.fromLTRB(190, -210, 210, -190)), {(10, -11)});
      // A window covering everything (populated-cell walk path).
      expect(cells(const Rect.fromLTRB(-1000, -1000, 1000, 1000)), {
        (10, 10),
        (10, -11),
        (-11, 10),
        (-11, -11),
      });
      final east = grid.concat(
        grid.cellsOverlapping(const Rect.fromLTRB(150, -250, 250, 250)),
        grid.segmentsIn,
      );
      expect(east.length, 8, reason: 'both eastern segments, no western ones');
      expect(
        [for (var i = 0; i < east.length; i += 2) east[i]].every((x) => x > 0),
        isTrue,
      );
    });

    test('views larger than the data clip to one stable cell range', () {
      final grid = gridOf(([-100, -100, 100, 100]));
      expect(
        grid.cellRangeFor(const Rect.fromLTRB(-900, -900, 900, 900)),
        grid.cellRangeFor(const Rect.fromLTRB(-950, -870, 880, 940)),
      );
      expect(
        grid.cellRangeFor(const Rect.fromLTRB(500, 500, 600, 600)).isEmpty,
        isTrue,
      );
    });
  });

  group('ProjectedOverlay per-frame caching', () {
    final segments = Float32List.fromList([
      for (var i = -150; i < 150; i += 10) ...[i.toDouble(), 0, i + 10.0, 0],
    ]);

    test('a pan within the same cells builds nothing', () {
      final overlay = overlayOf(
        const OverlayStyle(asset: 'x', color: Color(0xFFFFFFFF)),
        segments,
      );
      const size = Size(400, 400);
      final a = overlay.meshesFor(geometryAt(1), size);
      final panned = RadarGeometry.fromView(
        const Size(400, 400),
        200,
        view(1, 3, -2),
      );
      expect(overlay.meshesFor(panned, size), [for (final m in a) same(m)]);
      // Zooming in leaves fewer cells to draw.
      expect(
        overlay.segmentsFor(geometryAt(8), size).length,
        lessThan(overlay.segmentsFor(geometryAt(1), size).length),
      );
    });

    test('a pan adds tiles around the first mesh, once each', () {
      // A line through each cell of 200 × 200, at 1 px/km: tiles of 16 cells,
      // 320 px.
      final overlay = overlayOf(
        const OverlayStyle(asset: 'x', color: Color(0xFFFFFFFF)),
        Float32List.fromList([
          for (var x = -100; x < 100; x++)
            for (var y = -100; y < 100; y++) ...[
              x * 20.0 + 5,
              y * 20.0 + 5,
              x * 20.0 + 15,
              y * 20.0 + 5,
            ],
        ]),
      );
      const size = Size(400, 400);
      RadarGeometry at(double dx) =>
          RadarGeometry.fromView(size, 200, view(1, dx, 0));
      final still = overlay.meshesFor(at(0), size);
      expect(still, hasLength(1), reason: 'one mesh of just what shows');

      final panned = overlay.meshesFor(at(200), size);
      expect(panned.first, same(still.single), reason: 'kept');
      expect(panned.length, greaterThan(1));
      final back = overlay.meshesFor(at(190), size);
      expect(back, [for (final m in panned) same(m)], reason: 'all kept');

      // Far away, those left behind go.
      final far = overlay.meshesFor(at(1500), size);
      expect(overlay.tiles.tileCount, far.length - 1);
      overlay.dispose();
      expect(overlay.tiles.tileCount, 0);
    });

    test('a view of no lines draws nothing', () {
      for (final dash in [null, const DashPattern(4, 3)]) {
        final overlay = overlayOf(
          OverlayStyle(asset: 'x', color: const Color(0xFFFFFFFF), dash: dash),
          segments,
        );
        const size = Size(400, 400);
        RadarGeometry at(double dx) =>
            RadarGeometry.fromView(size, 200, view(1, dx, 0));
        final away = at(5000);
        expect(overlay.segmentsFor(away, size), isEmpty);
        overlay
          ..meshesFor(away, size)
          ..meshesFor(at(0), size)
          ..meshesFor(away, size);
        overlay.dispose();
      }
    });

    testWidgets('a pan builds the tiles next to the view between frames', (
      tester,
    ) async {
      final tiles = LineTiles();
      addTearDown(tiles.clear);
      var built = 0;
      LineMesh build(CellRange range, CellRange except) {
        built++;
        return LineMesh.build(Float32List(0), strokes: [], unitsPerPx: 1);
      }

      void show(CellRange visible, {Object builtFor = 1}) =>
          tiles.show(visible, cellPx: 64, builtFor: builtFor, build: build);
      Future<void> frames() async {
        // Each builds at least one.
        for (var i = 0; i < 30; i++) {
          LineTiles.buildAhead([tiles]);
          tester.binding.scheduleFrame();
          await tester.pump();
        }
      }

      show(const CellRange(0, 0, 3, 3)); // one tile of 4 × 4 cells
      await frames();
      expect(built, 1, reason: 'nothing pans yet');
      show(const CellRange(0, 0, 3, 3));
      await frames();
      expect(tiles.tileCount, 9);

      final before = built;
      show(const CellRange(2, 0, 5, 3));
      expect(built, before, reason: 'already there');

      // A zoom before the callback runs: nothing is built for the old scale.
      LineTiles.buildAhead([tiles]);
      show(const CellRange(0, 0, 3, 3), builtFor: 2);
      tester.binding.scheduleFrame();
      await tester.pump();
      expect(tiles.tileCount, 0);
    });

    test('the first mesh and its tiles hold each cell in view once', () {
      final tiles = LineTiles();
      addTearDown(tiles.clear);
      final cells = <(int, int)>[];
      LineMesh build(CellRange range, CellRange except) {
        for (var x = range.ix0; x <= range.ix1; x++) {
          for (var y = range.iy0; y <= range.iy1; y++) {
            if (!except.contains(x, y)) cells.add((x, y));
          }
        }
        return LineMesh.build(Float32List(0), strokes: [], unitsPerPx: 1);
      }

      void show(CellRange visible) =>
          tiles.show(visible, cellPx: 64, builtFor: 1, build: build);
      show(const CellRange(-3, -3, 2, 2));
      expect(cells, hasLength(36));
      const panned = CellRange(-6, -2, -1, 3);
      show(panned);
      expect(cells.toSet(), hasLength(cells.length), reason: 'none twice');
      for (var x = panned.ix0; x <= panned.ix1; x++) {
        for (var y = panned.iy0; y <= panned.iy1; y++) {
          expect(cells, contains((x, y)));
        }
      }
    });

    test('dash cache keeps only the two most recent octaves', () {
      final overlay = overlayOf(
        const OverlayStyle(
          asset: 'x',
          color: Color(0xFFFFFFFF),
          dash: DashPattern(4, 3),
        ),
        segments,
      );
      for (final zoom in [1.0, 2.0, 4.0, 8.0, 4.0]) {
        overlay.segmentsFor(geometryAt(zoom), const Size(400, 400));
      }
      expect(overlay.cachedDashOctaves, [
        3,
        2,
      ], reason: 'LRU order: 8x, then 4x');
    });
  });

  group('levels of detail', () {
    test(
      'the coarsest level under half a pixel is chosen, one per zoom octave',
      () {
        for (final (pxPerKm, level) in [
          (4.0, 0),
          (3.01, 0),
          (3.0, 1), // 0.25 km = 0.75 px
          (2.0, 1),
          (1.0, 2),
          (0.75, 3),
          (0.51, 3), // the all-layers worst case: 1 km = 0.51 px
          (0.375, 4),
          (0.1875, 5),
          (0.09375, 6),
          (0.046875, 7),
          (0.0001, 7),
        ]) {
          expect(lodLevelFor(pxPerKm), level, reason: '$pxPerKm px/km');
        }
      },
    );

    test('grid cells stay bounded across the ladder', () {
      expect(lodTolerancesKm.map(lodCellKm), [
        20,
        20,
        20,
        40,
        80,
        160,
        320,
        640,
      ]);
    });

    test('an overlay draws from the level for the view', () {
      final full = Float32List.fromList([
        for (var i = -150; i < 150; i += 1) ...[i.toDouble(), 0, i + 1.0, 0],
      ]);
      final coarse = Float32List.fromList([-150, 0, 150, 0]);
      final overlay = ProjectedOverlay.of(
        const OverlayStyle(asset: 'x', color: Color(0xFFFFFFFF)),
        [
          for (final (level, km) in lodTolerancesKm.indexed)
            gridOf(level < 7 ? full : coarse, cellKm: lodCellKm(km)),
        ],
        tolerancesKm: lodTolerancesKm,
      );
      expect(
        overlay.segmentsFor(geometryAt(1), const Size(400, 400)).length,
        greaterThan(400),
      );
      expect(overlay.lastLevel, 2, reason: '400 px over 400 km: 1 px/km');
      // 0.02 px/km: 16 km is 0.32 px.
      expect(
        overlay.segmentsFor(geometryAt(0.02), const Size(400, 400)),
        coarse,
      );
      expect(overlay.lastLevel, 7);
    });

    test('finer layers hide when zoomed out', () {
      final byAsset = {
        for (final s in standardMapOverlays) s.asset.split('/').last: s,
      };
      Set<String> drawnAt(double pxPerKm) => {
        for (final MapEntry(:key, :value) in byAsset.entries)
          if (value.visibleAt(pxPerKm)) key,
      };
      expect(drawnAt(0.51), {
        'rivers.shp',
        'counties.shp',
        'highways.shp',
        'states.shp',
      });
      expect(drawnAt(0.45), {'highways.shp', 'counties.shp', 'states.shp'});
      expect(drawnAt(0.36), {'counties.shp', 'states.shp'});
      expect(drawnAt(0.3), {'states.shp'});
      expect(RadarViewport.minScaleForRange(460), closeTo(0.153, 0.001));
    });

    test('dashed layers go solid when zoomed out', () {
      final counties = overlayOf(
        const OverlayStyle(
          asset: 'x',
          color: Color(0xFFFFFFFF),
          dash: DashPattern(4, 3),
        ),
        Float32List.fromList([0, 0, 150, 0]),
      );
      double drawnKm(Float32List s) {
        var total = 0.0;
        for (var i = 0; i + 3 < s.length; i += 4) {
          total += math.sqrt(
            math.pow(s[i + 2] - s[i], 2) + math.pow(s[i + 3] - s[i + 1], 2),
          );
        }
        return total;
      }

      expect(counties.isDashedAt(0.5), isTrue);
      expect(counties.isDashedAt(0.49), isFalse);
      // 400 px over 1600 km: 0.25 px/km. Solid: all 150 km drawn.
      expect(
        drawnKm(counties.segmentsFor(geometryAt(0.25), const Size(400, 400))),
        closeTo(150, 1e-3),
      );
      // 1 px/km: dashed (the phase restarts per grid cell, so roughly half).
      final dashed = drawnKm(
        counties.segmentsFor(geometryAt(1), const Size(400, 400)),
      );
      expect(dashed, inInclusiveRange(0.4 * 150, 0.8 * 150));
    });
  });

  test('a site map fits every product from its radar, whatever the range', () {
    final frame = mockFrame(); // KTBW, 1 km range
    final site = SiteMapResource(
      27.705,
      -82.402,
      standardMapOverlays,
      null,
      const [],
      null,
    );
    expect(
      site.matches(frame, overlays: standardMapOverlays, cities: null),
      isTrue,
    );
    final elsewhere = SiteMapResource(
      40.866,
      -72.864,
      standardMapOverlays,
      null,
      const [],
      null,
    );
    expect(
      elsewhere.matches(frame, overlays: standardMapOverlays, cities: null),
      isFalse,
    );
    expect(
      site.matches(frame, overlays: const [], cities: null),
      isFalse,
      reason: 'other styles',
    );
  });

  test("a map centred on the site table's position is drawn shifted", () {
    const size = Size(400, 400);
    // TJFK: the table is 0.0011° from the position in its products.
    final site = SiteMapResource(
      40.5901,
      -73.8811,
      const [],
      null,
      const [],
      null,
    );
    bool matches(double lat, double lon) =>
        site.matchesAt(lat, lon, overlays: const [], cities: null);
    expect(matches(40.589, -73.880), isTrue);
    expect(matches(40.593, -73.880), isFalse);

    final offset = site.offsetKmFrom(40.589, -73.880);
    expect(offset.dx, closeTo(-0.0929, 1e-3), reason: 'the map is west');
    expect(offset.dy, closeTo(0.1223, 1e-3), reason: 'and north');
    final geometry = RadarGeometry.fromView(size, 1, Matrix4.identity());
    // The map's own (0, 0) lands where it is from the radar.
    expect(
      geometry.shiftedKm(offset).origin,
      geometry.kmToScreen(offset.dx, offset.dy),
    );
  });

  test('levels load when drawn, the nearest one standing in', () async {
    final asked = <int>[];
    final gates = [for (final _ in lodTolerancesKm) Completer<SegmentGrid>()];
    final overlay = ProjectedOverlay(
      const OverlayStyle(asset: 'x', color: Color(0xFFFFFFFF)),
      (level) {
        asked.add(level);
        return gates[level].future;
      },
    );
    var repaints = 0;
    overlay.addListener(() => repaints++);
    const size = Size(400, 400);
    Float32List draw(double zoom) =>
        overlay.segmentsFor(geometryAt(zoom), size);

    final prepared = overlay.prepare(1);
    expect(draw(1), isEmpty);
    expect(asked, [2], reason: 'once, though prepared and drawn');
    gates[2].complete(gridOf([0, 0, 2, 0]));
    await prepared;
    expect(repaints, 1);
    expect(draw(1), [0, 0, 2, 0]);

    // Zoomed in: level 2 until level 0 arrives.
    expect(draw(4), [0, 0, 2, 0]);
    expect(asked, [2, 0]);
    expect(overlay.lastLevel, 2);
    gates[0].complete(gridOf([0, 0, 1, 0]));
    await pumpEventQueue();
    expect(repaints, 2);
    expect(draw(4), [0, 0, 1, 0]);

    overlay.trim();
    expect(overlay.loadedLevels, [0], reason: 'the one last drawn');

    // Disposed with a level on its way: nothing happens when it arrives.
    draw(0.5);
    overlay.dispose();
    gates[3].complete(gridOf([0, 0, 3, 0]));
    await pumpEventQueue();
    expect(repaints, 2);
  });

  test('a map loads its visible lines, then cities, then the rest', () async {
    final asked = <String>[];
    final gates = <String, Completer<void>>{};
    Future<T> load<T>(String name, T value) {
      asked.add(name);
      return (gates[name] = Completer()).future.then((_) => value);
    }

    ProjectedOverlay lines(String name, {double minPxPerKm = 0}) =>
        ProjectedOverlay(
          OverlayStyle(
            asset: name,
            color: const Color(0xFFFFFFFF),
            minPxPerKm: minPxPerKm,
          ),
          (_) => load(name, gridOf([0, 0, 1, 0])),
        );
    final cities = CityLayer(
      standardCities,
      () => load('cities', [city('Tampa', 1, 0, 0)]),
    );
    final site = SiteMapResource(30, -80, const [], null, [
      lines('counties', minPxPerKm: 0.5),
      lines('states'),
    ], cities);
    var told = 0;
    cities.addListener(() => told++);

    final done = site.prepare(0.2);
    expect(asked, ['states']);
    gates['states']!.complete();
    await pumpEventQueue();
    expect(asked, ['states', 'cities']);
    expect(cities.cities, isEmpty);
    gates['cities']!.complete();
    await pumpEventQueue();
    expect((told, cities.cities.length), (1, 1));
    expect(asked, ['states', 'cities', 'counties']);
    gates['counties']!.complete();
    await done;
    await site.prepare(0.2);
    expect(asked, hasLength(3), reason: 'nothing is loaded twice');
    site.dispose();
  });

  test('a layer that fails to load leaves the others', () async {
    var tries = 0;
    final broken = ProjectedOverlay(
      const OverlayStyle(asset: 'x', color: Color(0xFFFFFFFF)),
      (_) async {
        tries++;
        throw StateError('offline');
      },
    );
    final cities = CityLayer(
      standardCities,
      () async => [city('Tampa', 1, 0, 0)],
    );
    final site = SiteMapResource(30, -80, const [], null, [broken], cities);
    await site.prepare(1);
    expect(cities.cities, hasLength(1));
    const size = Size(400, 400);
    expect(broken.segmentsFor(geometryAt(1), size), isEmpty);
    expect(tries, 1, reason: 'not asked again by the next paint');
    site.dispose();
  });

  test('the last maps shown are kept for their sites', () {
    SiteMapResource map(double lat) =>
        SiteMapResource(lat, -80, const [], null, const [], null);
    SiteMapRequest at(double lat) =>
        SiteMapRequest(lat, -80, overlays: const [], cities: null);
    final maps = [for (var lat = 30.0; lat < 33; lat++) map(lat)];
    maps.forEach(SiteMapResource.keep);
    SiteMapResource take(double lat) => SiteMapResource.take(at(lat));
    expect(take(32), same(maps[2]));
    expect(take(31), same(maps[1]));
    expect(SiteMapResource.isKept(at(30)), isFalse, reason: 'two at most');
    expect(SiteMapResource.isKept(at(31)), isFalse, reason: 'taken');
  });

  test('a stroke covers its width, whatever its feather', () {
    for (final width in [0.3, 0.75, 1.0, 1.5, 3.25]) {
      for (final feather in [1.0, 0.4]) {
        final p = StrokeProfile(width, feather: feather);
        // The area of the trapezoid across the line.
        expect(p.opacity * (p.inner + p.outer), closeTo(width, 1e-9));
        expect(p.opacity, lessThanOrEqualTo(1));
      }
    }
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
      expect(minimumPopulationForView(1, 1), 250000);
      expect(minimumPopulationForView(2.99, 1), 250000);
      expect(minimumPopulationForView(3, 1), 50000);
      expect(minimumPopulationForView(10, 1), 50000);
      expect(minimumPopulationForView(10.01, 1), -1);
      expect(shown(1), ['Big']);
    });

    test('wide views show only cities over a million', () {
      expect(minimumPopulationForView(0.3, 0.149), 1000000);
      expect(minimumPopulationForView(0.3, 0.15), 250000);
      // 0.1 px/km: the 800,000 city is hidden, a 2,000,000 one shown.
      final wide = [city('Huge', 2000000, 300, 0), ...cities];
      final placed = placeCities(
        cities: wide,
        geometry: geometryAt(0.1),
        canvasSize: const Size(400, 400),
        labelSize: (_) => label,
      ).map((p) => wide[p.index].name);
      expect(placed, ['Huge']);
    });

    test('cities off the canvas are skipped', () {
      // At 4x about the radar, ±50 km is ±200 px: Big lands at x=0, Mid at
      // x=400 (just outside a [0, 400) canvas).
      expect(shown(4), ['Big']);
      final g = RadarGeometry.fromView(
        const Size(400, 400),
        200,
        view(4, -600, -600),
      );
      expect(g.kmToScreen(-50, 0), const Offset(0, 200));
    });

    test('all cities above 10x when on screen', () {
      final g = RadarGeometry.fromView(
        const Size(400, 400),
        200,
        view(11, 200 - 11 * 200, 200 - 11 * 200 - 400),
      );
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
      expect(
        boxes[0].left,
        placed[0].marker.dx + 4,
        reason: 'label sits right of the marker',
      );
      expect(
        boxes[0].center.dy,
        placed[0].marker.dy,
        reason: 'vertically centred',
      );
    });

    test(
      'larger cities win label space regardless of list position in space',
      () {
        final placed = placeCities(
          cities: [city('Large', 900000, 10, 0), city('Small', 800000, 0, 0)],
          geometry: geometryAt(1),
          canvasSize: const Size(400, 400),
          labelSize: (_) => const Size(60, 12),
        );
        expect(placed.map((p) => p.label != null), [true, false]);
      },
    );
  });

  test('RadarGeometry exposes zoom and base scale', () {
    final g = geometryAt(6);
    expect(g.zoom, 6);
    expect(g.basePxPerKm, closeTo(1.0, 1e-12));
    expect(g.pxPerKm, closeTo(6.0, 1e-12));
  });

  group('interstates', () {
    final byAsset = {
      for (final s in standardMapOverlays) s.asset.split('/').last: s,
    };

    test(
      'are drawn muted yellow with a dark casing, above the county dashes',
      () {
        expect(standardMapOverlays.map((s) => s.asset.split('/').last), [
          'rivers.shp',
          'counties.shp',
          'highways.shp',
          'states.shp',
        ]);
        final highways = byAsset['highways.shp']!;
        expect(highways.color, const Color(0xE6D0B128));
        expect(highways.strokeWidth, 1.25);
        expect(highways.casing, const Color(0x99101418));
        expect(highways.casingWidth, 1.0);
        for (final other in ['rivers.shp', 'counties.shp', 'states.shp']) {
          expect(byAsset[other]!.casing, isNull, reason: other);
        }
        expect(
          highways,
          isNot(
            OverlayStyle(
              asset: highways.asset,
              color: highways.color,
              strokeWidth: 1.25,
              minPxPerKm: 0.4,
            ),
          ),
          reason: 'the casing is part of the style',
        );
      },
    );

    test('a cased layer draws its outline first, wider, then the line', () {
      final segments = Float32List.fromList([-50, 0, 50, 0]);
      final overlay = overlayOf(byAsset['highways.shp']!, segments);
      final canvas = RecordingCanvas();
      // 400 × 400 over 200 km: 1 px/km.
      OverlayPainter(
        overlays: [overlay],
        maxRangeKm: 200,
      ).paint(canvas, const Size(400, 400));
      expect(canvas.meshes, 2, reason: 'one call for the casing, one the line');

      // Panned within the same cells: the same mesh.
      const size = Size(400, 400);
      LineMesh mesh(double zoom) =>
          overlay.meshesFor(geometryAt(zoom), size).first;
      final first = mesh(1);
      expect(mesh(1), same(first));
      expect(mesh(1.01), same(first));
      expect(mesh(1.2), isNot(same(first)));
      overlay.dispose();
    });
  });
}
