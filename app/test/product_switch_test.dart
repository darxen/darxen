import 'dart:typed_data';

import 'package:darxen/src/rust/api/annotation.dart';
import 'package:darxen/src/rust/api/live.dart';
import 'package:darxen/src/rust/api/products.dart';
import 'package:darxen/widgets/radar_source_controller.dart';
import 'package:flutter_test/flutter_test.dart';

import 'fake_catalog.dart';
import 'radar_loop_player_test.dart' show window;
import 'site_switch_test.dart' show FakeSources;

/// What `liveUriForSite` does: velocity stays velocity on a TDWR,
/// everything else becomes its long-range reflectivity; a tilt below 0.5°
/// becomes 0.5° at a site without one; no product is the site's default.
String uriForSite(String icao, String product) {
  if (icao.startsWith('T'))
    return 'live://$icao/${product.endsWith('U') || product.startsWith('TV') ? 'TV0' : 'TZL'}';
  final subHalf = subHalfDegreeSites.contains(icao);
  if (product.isEmpty) return 'live://$icao/${subHalf ? 'NXQ' : 'N0Q'}';
  if (RegExp('^N[XYZ]').hasMatch(product) && !subHalf)
    return 'live://$icao/N0${product[2]}';
  return 'live://$icao/${product.startsWith('T') ? 'N0Q' : product}';
}

FrameInfo frameInfo({double elevation = 0.5, int vcp = 215}) => FrameInfo(
  elevationNumber: 1,
  siteIcao: 'KTBW',
  productCode: 94,
  vcp: vcp,
  operationalMode: 2,
  elevationDeg: elevation,
  volumeScanEpoch: 0,
  volumeScanNumber: 1,
  radarHeightFt: 0,
  scaleKind: ScaleKind.linear,
  scaleA: -32,
  scaleB: 0.5,
  scaleC: 0,
  scaleD: 0,
  scaleFlag: false,
  scaleFirstLevel: 0,
  scaleLastLevel: 0,
  scaleCodes: Uint16List(0),
);

void main() {
  late FakeSources fakes;
  late RadarSourceController sources;

  /// A KTBW reflectivity source with frames 0–3, disposed (with its warm
  /// timer) before the test's timer check.
  Future<void> start(WidgetTester tester) async {
    fakes = FakeSources();
    sources = RadarSourceController(
      'live://KTBW/N0Q',
      open: fakes.open,
      uriForSite: uriForSite,
      catalog: FakeCatalog(),
    );
    addTearDown(sources.dispose);
    await fakes.send(tester, 'live://KTBW/N0Q', window(0, 3));
  }

  testWidgets(
    'a product switch keeps the site and shows the old picture until the first frame',
    (tester) async {
      await start(tester);
      final reflectivity = sources.active!;
      reflectivity.setFrameCount(20);

      sources.selectProduct(Family.velocity);
      expect(fakes.opened.last, (
        'live://KTBW/N0U',
        20,
      ), reason: 'same site and tilt, frame count kept');
      expect(sources.active, same(reflectivity), reason: 'nothing to show yet');
      expect(sources.selectedSite, 'KTBW');
      expect(
        sources.selectedProduct?.family,
        Family.velocity,
        reason: 'the toolbar marks the new product',
      );
      expect(sources.status, (text: 'Loading Velocity ~0.5°…', error: false));

      await fakes.send(tester, 'live://KTBW/N0U', window(0, 3));
      expect(sources.activeUri, 'live://KTBW/N0U');
      expect(sources.activeSite, 'KTBW');
      expect(
        sources.warm,
        same(reflectivity),
        reason: 'the previous product stays warm',
      );
      expect(fakes.disposed, isEmpty);
      expect(sources.status, isNull);
    },
  );

  testWidgets(
    'switching back within 5 min reuses the warm source at its loop position',
    (tester) async {
      await start(tester);
      final reflectivity = sources.active!..select(1);
      sources.selectProduct(Family.velocity);
      await fakes.send(tester, 'live://KTBW/N0U', window(0, 3));
      final velocity = sources.active!;
      final opened = fakes.opened.length;

      await tester.pump(const Duration(minutes: 4));
      expect(sources.hasPrevious, isTrue);
      sources.previousProduct();
      expect(fakes.opened.length, opened, reason: 'no new watch');
      expect(sources.active, same(reflectivity), reason: 'instant');
      expect(reflectivity.selectedIndex, 1, reason: 'its loop position');
      expect(sources.warm, same(velocity), reason: 'the two swap');

      // Five minutes later the warm one stops.
      await tester.pump(const Duration(minutes: 5));
      expect(sources.warm, isNull);
      expect(fakes.disposed, ['live://KTBW/N0U']);
    },
  );

  testWidgets('a third product disposes the warm one', (tester) async {
    await start(tester);
    sources.selectProduct(Family.velocity);
    await fakes.send(tester, 'live://KTBW/N0U', window(0, 3));
    sources.selectProduct(Family.stormRelativeVelocity);
    expect(fakes.opened.last.$1, 'live://KTBW/N0S');
    await fakes.send(tester, 'live://KTBW/N0S', window(0, 3));
    expect(fakes.disposed, ['live://KTBW/N0Q']);
    expect(sources.warm, isNotNull);
    expect(sources.activeUri, 'live://KTBW/N0S');
    sources.previousProduct();
    expect(
      sources.activeUri,
      'live://KTBW/N0U',
      reason: 'back is the product just left',
    );
  });

  testWidgets('a site switch drops the warm product; the family carries over', (
    tester,
  ) async {
    await start(tester);
    sources.selectProduct(Family.velocity);
    await fakes.send(tester, 'live://KTBW/N0U', window(0, 3));
    sources.selectSite('TTPA');
    expect(
      fakes.opened.last.$1,
      'live://TTPA/TV0',
      reason: 'Velocity stays selected',
    );
    await fakes.send(tester, 'live://TTPA/TV0', window(0, 3));
    expect(fakes.disposed, ['live://KTBW/N0Q', 'live://KTBW/N0U']);
    expect(sources.warm, isNull);
    expect(sources.hasPrevious, isFalse);
    expect(sources.selectedIsTdwr, isTrue);
    expect(sources.offers(Family.correlationCoefficient), isFalse);
    final opened = fakes.opened.length;
    sources.selectProduct(Family.correlationCoefficient);
    expect(fakes.opened.length, opened, reason: 'not offered: nothing happens');
    expect(sources.tiltsOf(Family.reflectivity).map((t) => t.id), [
      '0',
      '1',
      '2',
      'lr',
    ]);
  });

  testWidgets(
    'tilts step lowest first, keep across families, and pick the nearest angle',
    (tester) async {
      await start(tester);
      sources.stepTilt(-1);
      expect(fakes.opened.length, 1, reason: 'already the lowest');
      sources.stepTilt(1);
      expect(fakes.opened.last.$1, 'live://KTBW/NAQ');
      await fakes.send(tester, 'live://KTBW/NAQ', window(0, 3));
      sources.selectTilt('b');
      await fakes.send(tester, 'live://KTBW/NBQ', window(0, 3));
      sources.selectProduct(Family.correlationCoefficient);
      expect(fakes.opened.last.$1, 'live://KTBW/NBC', reason: 'the same tilt');
      await fakes.send(tester, 'live://KTBW/NBC', window(0, 3));
      sources.selectProduct(Family.stormRelativeVelocity);
      expect(
        fakes.opened.last.$1,
        'live://KTBW/N1S',
        reason: 'no 1.8° SRV: 1.3° is nearest',
      );
      sources.selectTilt('3');
      expect(fakes.opened.last.$1, 'live://KTBW/N3S');
    },
  );

  testWidgets('tilt labels show the real angle once a frame has been seen', (
    tester,
  ) async {
    await start(tester);
    final a = sources.tiltsOf(Family.reflectivity)[1];
    expect(sources.labelOfTilt(Family.reflectivity, a), '~0.9°');
    sources.selectTilt('a');
    await fakes.send(tester, 'live://KTBW/NAQ', window(0, 3));
    sources.noteFrame(frameInfo(elevation: 0.87));
    expect(sources.labelOfTilt(Family.reflectivity, a), '0.9°');
    expect(sources.realAngle(Family.reflectivity, 'a'), 0.87);
    expect(
      sources.realAngle(Family.velocity, 'a'),
      isNull,
      reason: 'per family',
    );
  });

  testWidgets('a tilt with no recent scans says so', (tester) async {
    await start(tester);
    sources.selectTilt('b');
    // Its newest scan is 35 minutes behind tilt 0's.
    await fakes.send(tester, 'live://KTBW/NBQ', window(-4, -4));
    sources.noteFrame(frameInfo(elevation: 1.8, vcp: 35));
    expect(sources.isStale(Family.reflectivity, 'b'), isTrue);
    expect(sources.status, (
      text: 'No recent scans at this tilt (VCP 35)',
      error: false,
    ));
    // Tilt 0 is the warm product: back at once, and current.
    sources.selectTilt('0');
    expect(sources.activeUri, 'live://KTBW/N0Q');
    expect(sources.isStale(Family.reflectivity, '0'), isFalse);
    expect(sources.status, isNull);
    expect(
      sources.isStale(Family.reflectivity, 'b'),
      isTrue,
      reason: 'the menu still marks it',
    );
  });

  testWidgets(
    'the 24-hour precipitation a day old is current; the 1 hour 30 min behind is stale',
    (tester) async {
      await start(tester);
      final newest = sources.active!.frames.last.scanTimeEpoch.toInt();
      sources.selectProduct(Family.precipitation, tiltId: '24h');
      expect(fakes.opened.last.$1, 'live://KTBW/DU6');
      // From the cache, before any listing: 20 h older than tilt 0's.
      final day = [
        for (final (i, hours) in [68, 44, 20].indexed)
          LiveFrameInfo(
            path: 'd$i',
            scanTimeEpoch: newest - hours * 3600,
            seq: i,
            cut: FrameCut.unknown,
            sailsIndex: 0,
          ),
      ];
      await fakes.send(tester, 'live://KTBW/DU6', day, listed: false);
      expect(
        sources.activeUri,
        'live://KTBW/DU6',
        reason: 'not held back by the fresh gate',
      );
      expect(sources.activeIsStale, isFalse);
      expect(sources.activeHasNoRecentScans(newest), isFalse);
      expect(sources.status, isNull);
      expect(sources.activeHasNoRecentScans(newest + 6 * 3600), isTrue);

      sources.selectProduct(Family.precipitation, tiltId: '1h');
      expect(fakes.opened.last.$1, 'live://KTBW/DAA');
      await fakes.send(tester, 'live://KTBW/DAA', window(-3, -3));
      expect(sources.activeUri, 'live://KTBW/DAA');
      expect(sources.isStale(Family.precipitation, '1h'), isTrue);
      expect(sources.isStale(Family.precipitation, '24h'), isFalse);
    },
  );

  testWidgets(
    'precipitation starts at 1 hour, and leaving it restores the tilt',
    (tester) async {
      await start(tester);
      sources.selectTilt('1');
      await fakes.send(tester, 'live://KTBW/N1Q', window(0, 3));
      sources.selectProduct(Family.precipitation);
      expect(fakes.opened.last.$1, 'live://KTBW/DAA');
      await fakes.send(tester, 'live://KTBW/DAA', window(0, 3));
      expect(
        sources.productLabel(sources.selectedProduct!),
        'Precipitation 1 hour',
      );
      sources.selectTilt('st');
      expect(fakes.opened.last.$1, 'live://KTBW/DTA');
      await fakes.send(tester, 'live://KTBW/DTA', window(0, 3));
      sources.selectProduct(Family.precipitationRate);
      expect(fakes.opened.last.$1, 'live://KTBW/DPR');
      await fakes.send(tester, 'live://KTBW/DPR', window(0, 3));
      expect(
        sources.productLabel(sources.selectedProduct!),
        'Precipitation rate',
      );
      sources.selectProduct(Family.reflectivity);
      expect(
        (sources.selectedProduct!.family, sources.selectedProduct!.tiltId),
        (Family.reflectivity, '1'),
      );
    },
  );
}
