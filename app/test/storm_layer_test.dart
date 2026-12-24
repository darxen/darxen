import 'dart:async';
import 'dart:typed_data';

import 'package:darxen/src/rust/api/annotation.dart' show FrameCut;
import 'package:darxen/src/rust/api/live.dart';
import 'package:darxen/src/rust/api/overlay.dart' show CityPoint;
import 'package:darxen/src/rust/api/storms.dart';
import 'package:darxen/src/storm_feed.dart';
import 'package:darxen/widgets/live_radar.dart';
import 'package:darxen/widgets/radar_geometry.dart';
import 'package:darxen/widgets/radar_info_overlay.dart';
import 'package:darxen/widgets/storm_details.dart';
import 'package:darxen/widgets/storm_layers_menu.dart';
import 'package:darxen/widgets/storm_painter.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'live_radar_controller_test.dart' show testAnnotationConfig, update;

StormCellDto cell(
  String id, {
  double x = 0,
  double y = 0,
  List<double> forecast = const [],
  String hail = 'none',
  List<StormTableDto> tables = const [],
}) => StormCellDto(
  id: id,
  xKm: x,
  yKm: y,
  azimuthDeg: 0,
  rangeNmi: 0,
  past: Float32List(0),
  forecast: Float32List.fromList(forecast),
  movementFromDeg: forecast.isEmpty ? null : 225,
  movementKts: forecast.isEmpty ? null : 30,
  poh: 100,
  posh: 40,
  maxHailIn: 1,
  hailLevel: hail,
  severity: 'none',
  mesos: const [],
  tvs: const [],
  tables: tables,
);

StormSceneDto scene(
  List<StormCellDto> cells, {
  List<StormMesoDto> mesos = const [],
}) => StormSceneDto(cells: cells, mesos: mesos, tvs: const []);

/// The four storm watches of a test, by URI, each fed by hand.
class FakeWatches {
  final streams = <String, StreamController<LiveUpdate>>{};
  final opened = <String>[];

  /// Whether each URI's watch was last paused or resumed.
  final paused = <String, bool>{};

  LiveRadarController open(String uri, int frameCount) {
    opened.add(uri);
    final updates = streams[uri] = StreamController<LiveUpdate>();
    return LiveRadarController(
      updates.stream,
      frameCount: frameCount,
      onDispose: () => streams.remove(uri),
      onPaused: (p) => paused[uri] = p,
    );
  }

  /// Gives product [product] files of [volumes] (Unix seconds).
  void send(String site, String product, List<int> volumes) =>
      streams['live://$site/$product']!.add(
        update([
          for (final v in volumes)
            LiveFrameInfo(
              path: '/cache/$product/$v',
              scanTimeEpoch: v,
              seq: 0,
              cut: FrameCut.unknown,
              sailsIndex: 0,
            ),
        ]),
      );
}

void main() {
  test('scenes match frames by volume', () {
    const volumes = [1000, 1300, 1600];
    expect(sceneForVolume(1300, volumes), 1300);
    expect(
      sceneForVolume(1450, volumes),
      1300,
      reason: 'a SAILS cut of that volume',
    );
    expect(sceneForVolume(2200, volumes), 1600);
    expect(
      sceneForVolume(2201, volumes),
      isNull,
      reason: 'over ten minutes old',
    );
    expect(sceneForVolume(900, volumes), isNull);
  });

  group('StormLayer', () {
    test('pauses its watches out of sight, and opens new ones paused', () {
      final watches = FakeWatches();
      final layer = StormLayer(
        visible: true,
        open: watches.open,
        parse: (_) async => scene(const []),
      );
      addTearDown(layer.dispose);
      layer.follow(site: 'KTLX');
      layer.setForeground(false);
      expect(watches.paused.values, [true, true, true, true]);
      layer.follow(site: 'KFWS');
      expect(
        watches.paused['live://KFWS/NST'],
        isTrue,
        reason: 'opened paused',
      );
      layer.setForeground(true);
      expect(watches.paused['live://KFWS/NST'], isFalse);
    });

    test('is off by default, watching nothing until shown', () {
      final watches = FakeWatches();
      final layer = StormLayer(
        open: watches.open,
        parse: (_) async => scene(const []),
      );
      addTearDown(layer.dispose);
      layer.follow(site: 'KTLX');
      expect(layer.visible, isFalse);
      expect(watches.opened, isEmpty);
      layer.toggle();
      expect(watches.opened, hasLength(4));
    });

    test('watches the four products, joins each volume once, and gives frames their own scene', () async {
      final watches = FakeWatches();
      final parsed = <List<String>>[];
      final layer = StormLayer(
        visible: true,
        open: watches.open,
        parse: (paths) async {
          parsed.add(paths);
          return scene([cell('V${paths.first.split('/').last}')]);
        },
      );
      addTearDown(layer.dispose);
      layer.follow(site: 'KTLX', frameCount: 6);
      expect(watches.opened, [
        'live://KTLX/NST',
        'live://KTLX/NHI',
        'live://KTLX/NMD',
        'live://KTLX/NTV',
      ]);
      watches.send('KTLX', 'NST', [1000, 1300]);
      watches.send('KTLX', 'NHI', [1000, 1300]);
      // No circulations or TVSs: their windows are empty.
      watches.send('KTLX', 'NMD', []);
      watches.send('KTLX', 'NTV', []);
      await pumpEventQueue();
      expect(layer.volumes, [1000, 1300]);
      // Two volumes: a frame of each shows its own.
      expect(layer.sceneFor(1000)!.cells.single.id, 'V1000');
      expect(layer.sceneFor(1350)!.cells.single.id, 'V1300');
      expect(parsed.last, ['/cache/NHI/1300', '/cache/NST/1300']);
      final count = parsed.length;
      // Nothing new: nothing parsed again.
      watches.send('KTLX', 'NST', [1000, 1300]);
      await pumpEventQueue();
      expect(parsed, hasLength(count));
      // A volume drops out of the window; a newer one arrives.
      watches.send('KTLX', 'NST', [1300, 1600]);
      watches.send('KTLX', 'NHI', [1300, 1600]);
      await pumpEventQueue();
      expect(layer.volumes, [1300, 1600]);
      expect(layer.sceneFor(1000), isNull);
    });

    test('K hides the group and stops watching; TDWRs have none', () async {
      final watches = FakeWatches();
      final layer = StormLayer(
        open: watches.open,
        parse: (_) async => scene([cell('C0')]),
        visible: true,
      );
      addTearDown(layer.dispose);
      layer.follow(site: 'KTBW');
      watches.send('KTBW', 'NST', [1000]);
      await pumpEventQueue();
      expect(layer.sceneFor(1000), isNotNull);
      layer.toggle();
      expect(layer.visible, isFalse);
      expect(layer.sceneFor(1000), isNull);
      expect(watches.streams, isEmpty, reason: 'stopped');
      layer.toggle();
      expect(watches.streams, hasLength(4));
      expect(layer.sceneFor(1000), isNotNull, reason: 'kept');

      layer.follow(site: 'TTPA', tdwr: true);
      expect(layer.available, isFalse);
      expect(watches.streams, isEmpty);
      expect(layer.sceneFor(1000), isNull);
    });

    test('shown again, parses only what is new', () async {
      final watches = FakeWatches();
      final parsed = <List<String>>[];
      final layer = StormLayer(
        visible: true,
        open: watches.open,
        parse: (paths) async {
          parsed.add(paths);
          return scene([cell('C${paths.length}')]);
        },
      );
      addTearDown(layer.dispose);
      layer.follow(site: 'KTLX');
      Future<void> report(List<int> volumes) async {
        for (final product in stormProducts) {
          watches.send('KTLX', product, volumes);
          await pumpEventQueue();
        }
      }

      await report([1000, 1300]);
      expect(
        parsed.where((p) => p.first.endsWith('1000')).map((p) => p.length),
        [1, 4],
        reason: 'at once with what there is, then with everything',
      );
      expect(layer.sceneFor(1000)!.cells.single.id, 'C4');

      parsed.clear();
      layer.toggle();
      layer.toggle();
      await report([1000, 1300]);
      expect(parsed, isEmpty);
      expect(layer.sceneFor(1000)!.cells.single.id, 'C4');

      layer.toggle();
      layer.toggle();
      await report([1300, 1600]);
      expect(parsed.map((p) => p.first), everyElement(endsWith('1600')));
      expect(layer.volumes, [1300, 1600]);
    });

    testWidgets('a watch that says nothing holds the others up only so long', (
      tester,
    ) async {
      final watches = FakeWatches();
      final layer = StormLayer(
        visible: true,
        open: watches.open,
        parse: (paths) async => scene([cell('C${paths.length}')]),
      );
      layer.follow(site: 'KTLX');
      watches.send('KTLX', 'NST', [1000]);
      await tester.pump();
      watches.send('KTLX', 'NHI', [1000]);
      await tester.pump();
      expect(layer.sceneFor(1000)!.cells.single.id, 'C1');
      await tester.pump(StormLayer.settleTime);
      expect(layer.sceneFor(1000)!.cells.single.id, 'C2');
      layer.dispose();
    });

    test('files that come during a parse go into one more', () async {
      final watches = FakeWatches();
      final gates = <Completer<StormSceneDto>>[];
      final sizes = <int>[];
      final layer = StormLayer(
        visible: true,
        open: watches.open,
        parse: (paths) {
          sizes.add(paths.length);
          gates.add(Completer());
          return gates.last.future;
        },
      );
      addTearDown(layer.dispose);
      layer.follow(site: 'KTLX');
      for (final product in stormProducts) {
        watches.send('KTLX', product, [1000]);
        await pumpEventQueue();
      }
      expect(sizes, [1]);
      gates[0].complete(scene([cell('C1')]));
      await pumpEventQueue();
      expect(sizes, [1, 4]);
      gates[1].complete(scene([cell('C4')]));
      await pumpEventQueue();
      expect(sizes, [1, 4]);
      expect(layer.sceneFor(1000)!.cells.single.id, 'C4');
    });

    test('hit tests cells within 12 px, nearest first', () async {
      final watches = FakeWatches();
      final layer = StormLayer(
        visible: true,
        open: watches.open,
        parse: (_) async =>
            scene([cell('C0', x: 10, y: 10), cell('C1', x: 14, y: 10)]),
      );
      addTearDown(layer.dispose);
      layer.follow(site: 'KTBW');
      watches.send('KTBW', 'NST', [1000]);
      await pumpEventQueue();
      // 400 × 400 over 200 km: 1 px per km.
      final geometry = RadarGeometry.fromView(
        const Size(400, 400),
        200,
        Matrix4.identity(),
      );
      Offset at(double x, double y) => geometry.kmToScreen(x, y);
      expect(layer.hitTest(1000, geometry, at(11, 10))?.cell?.id, 'C0');
      expect(layer.hitTest(1000, geometry, at(13.5, 10))?.cell?.id, 'C1');
      expect(layer.hitTest(1000, geometry, at(10, 30)), isNull);
    });
  });

  group('StormPainter', () {
    test(
      'one marker per cell, a forecast line only for cells with a forecast',
      () {
        final painter = StormPainter(
          scene: scene([
            cell('C0', forecast: const [5, 5, 10, 10]),
            cell('L1'),
            cell('W5', x: 20, forecast: const [25, 5], hail: 'large'),
          ]),
          layers: const StormLayers(),
          maxRangeKm: 200,
        );
        painter.paint(_NullCanvas(), const Size(400, 400));
        expect(painter.cellMarkers, 3);
        expect(painter.forecastLines, 2);

        final noTracks = StormPainter(
          scene: painter.scene,
          layers: const StormLayers(tracks: false),
          maxRangeKm: 200,
        )..paint(_NullCanvas(), const Size(400, 400));
        expect(noTracks.forecastLines, 0);
        expect(noTracks.cellMarkers, 3);
      },
    );

    test('hail colours', () {
      expect(hailColor('none'), isNull);
      expect(hailColor('hail'), const Color(0xFF4CD964));
      expect(hailColor('large'), const Color(0xFFFF3B30));
    });
  });

  group('details', () {
    test('arrival near a city along the forecast', () {
      const cities = [
        CityPoint(name: 'Moore', dxKm: 10, dyKm: 0, population: 60000),
        CityPoint(name: 'Far', dxKm: 100, dyKm: 100, population: 900000),
      ];
      // 0 → 20 km east in 15 minutes: within 5 km of Moore at minute 4.
      final forecast = Float32List.fromList([20, 0, 40, 0]);
      expect(arrivalNear(0, 0, forecast, cities), ('Moore', 4));
      expect(arrivalNear(10, 0, forecast, cities), ('Moore', 0));
      expect(arrivalNear(0, 50, forecast, cities), isNull);
      expect(arrivalNear(0, 0, Float32List(0), cities), isNull);
    });

    test('facts', () {
      expect(compassPoint(69), 'ENE');
      final facts = stormFacts(
        cell('C0', forecast: const [5, 5]),
        site: 'KTBW',
      );
      expect(facts, contains('Moving NE (45°) at 30 kt'));
      expect(facts, contains('Hail 100 % · severe 40 % · up to 1 in'));
      expect(stormFacts(cell('L1')), contains('New cell: no track yet'));
    });

    testWidgets('the sheet shows the facts and the table rows, selectable', (
      tester,
    ) async {
      final c0 = cell(
        'C0',
        forecast: const [5, 5],
        tables: const [
          StormTableDto(
            title: 'Storm tracking',
            header: [' STORM', '  ID     AZRAN'],
            rows: ['  C0     202/149'],
          ),
        ],
      );
      await tester.pumpWidget(
        MaterialApp(
          home: Scaffold(
            body: StormDetailsSheet(
              hit: StormHit(cell: c0),
              site: 'KTBW',
            ),
          ),
        ),
      );
      expect(find.text('Storm C0'), findsOneWidget);
      expect(find.text('0° / 0 nmi from KTBW'), findsOneWidget);
      expect(find.text('Storm tracking'), findsOneWidget);
      final table = tester
          .widget<SelectableText>(find.byType(SelectableText))
          .data!;
      expect(table.split('\n').last, '  C0     202/149');
    });
  });

  testWidgets('K and the toolbar menu switch the layers; a TDWR has no menu', (
    tester,
  ) async {
    final layer = StormLayer(
      open: FakeWatches().open,
      parse: (_) async => scene(const []),
      visible: true,
    );
    addTearDown(layer.dispose);
    layer.follow(site: 'KTBW');
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: StormScope(
            layer: layer,
            child: RadarInfoShortcuts(
              config: ValueNotifier(testAnnotationConfig),
              child: const Align(
                alignment: Alignment.topRight,
                child: StormLayersMenu(),
              ),
            ),
          ),
        ),
      ),
    );
    await tester.sendKeyEvent(LogicalKeyboardKey.keyK);
    expect(layer.visible, isFalse);
    await tester.sendKeyEvent(LogicalKeyboardKey.keyK);
    expect(layer.visible, isTrue);

    await tester.tap(find.byKey(const Key('stormLayers')));
    await tester.pumpAndSettle();
    await tester.tap(menuItem('Hail'));
    await tester.pumpAndSettle();
    expect(layer.layers, const StormLayers(hail: false));
    await tester.tap(find.byKey(const Key('stormLayers')));
    await tester.pumpAndSettle();
    await tester.tap(menuItem('Storm cells (K)'));
    await tester.pumpAndSettle();
    expect(layer.visible, isFalse);

    layer.follow(site: 'TTPA', tdwr: true);
    await tester.pump();
    expect(find.byKey(const Key('stormLayers')), findsNothing);
  });
}

/// The menu item labelled [label].
Finder menuItem(String label) => find
    .ancestor(
      of: find.text(label),
      matching: find.byWidgetPredicate((w) => w is CheckedPopupMenuItem),
    )
    .first;

/// A canvas that draws nothing.
class _NullCanvas implements Canvas {
  @override
  dynamic noSuchMethod(Invocation invocation) => null;
}
