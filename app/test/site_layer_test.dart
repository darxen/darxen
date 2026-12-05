import 'dart:math' as math;
import 'dart:typed_data';

import 'package:darxen/src/rust/api/annotation.dart';
import 'package:darxen/src/rust/api/overlay.dart';
import 'package:darxen/src/rust/api/sites.dart';
import 'package:darxen/widgets/city_painter.dart';
import 'package:darxen/widgets/radar_geometry.dart';
import 'package:darxen/widgets/radar_info_overlay.dart';
import 'package:darxen/widgets/site_layer.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';

RadarSiteInfo site(String icao, {SiteNetwork network = SiteNetwork.wsr88D}) =>
    RadarSiteInfo(
      icao: icao,
      network: network,
      name: 'Somewhere',
      state: 'FL',
      latDeg: 0,
      lonDeg: 0,
      elevationFt: 0,
    );

/// Sites at fixed km positions around a radar at (27, −82), with a flat
/// km ↔ degree mapping standing in for the bridge's projection.
class FakeSiteLookup implements SiteLookup {
  FakeSiteLookup(this.sites, this.km);

  @override
  final List<RadarSiteInfo> sites;

  /// Each site's (x, y) km from the radar.
  final List<(double, double)> km;

  static const lat0 = 27.0, lon0 = -82.0, kmPerDeg = 111.0;
  final unprojected = <(double, double)>[];

  @override
  Float32List project(double siteLat, double siteLon) => Float32List.fromList([
    for (final (x, y) in km) ...[x, y],
  ]);

  @override
  (double, double) projectPoint(
    double siteLat,
    double siteLon,
    double lat,
    double lon,
  ) => ((lon - lon0) * kmPerDeg, (lat - lat0) * kmPerDeg);

  @override
  GeoPoint unproject(double siteLat, double siteLon, double xKm, double yKm) {
    unprojected.add((xKm, yKm));
    return GeoPoint(
      latDeg: lat0 + yKm / kmPerDeg,
      lonDeg: lon0 + xKm / kmPerDeg,
    );
  }

  @override
  int? nearest(double lat, double lon, double maxKm) {
    final (x, y) = projectPoint(lat0, lon0, lat, lon);
    int? best;
    var bestD = maxKm;
    for (final (i, (sx, sy)) in km.indexed) {
      final d = math.sqrt((sx - x) * (sx - x) + (sy - y) * (sy - y));
      if (d <= bestD) (best, bestD) = (i, d);
    }
    return best;
  }
}

class FakePicker extends ChangeNotifier implements SitePicker {
  @override
  bool sitesVisible = true;
  final selected = <String>[];

  @override
  String? selectedSite;

  @override
  void selectSite(String icao) => selected.add(icao);

  @override
  void toggleSites() {
    sitesVisible = !sitesVisible;
    notifyListeners();
  }
}

void main() {
  const canvas = Size(400, 400);
  // The radar sits left of centre: the current site is not the one nearest
  // the middle of the view.
  const geometry = RadarGeometry(
    origin: Offset(50, 200),
    pxPerKm: 1,
    maxRangeKm: 200,
  );

  Float32List positions(List<(double, double)> km) => Float32List.fromList([
    for (final (x, y) in km) ...[x, y],
  ]);

  test(
    'the current site is placed first; overlapping labels drop, pips stay',
    () {
      final placements = placeSites(
        // 0 at the radar; 1 nearer the centre but its label hits 0's; 2 at
        // the centre; 3 off screen; 4 past the hemisphere.
        positions: positions([
          (0, 0),
          (60, 0),
          (150, 30),
          (900, 0),
          (double.nan, double.nan),
        ]),
        current: 0,
        geometry: geometry,
        canvasSize: canvas,
        labelSize: (_) => const Size(100, 14),
      );
      expect(placements.map((p) => p.index), [
        0,
        2,
        1,
      ], reason: 'current, then by distance from centre');
      expect(placements[0].label, isNotNull);
      expect(
        placements[0].label!.left,
        50 + 3.5 + 5,
        reason: '5 px right of the pip',
      );
      expect(placements[1].label, isNotNull);
      expect(
        placements[2].label,
        isNull,
        reason: "1's label would cover the current site's",
      );
      expect(
        placements[2].pip,
        const Offset(110, 200),
        reason: 'its pip is still drawn',
      );

      // Without the current site, 1's label is free, but 0's would cover
      // 1's pip: dropped.
      final noCurrent = placeSites(
        positions: positions([(0, 0), (60, 0)]),
        current: null,
        geometry: geometry,
        canvasSize: canvas,
        labelSize: (_) => const Size(100, 14),
      );
      expect(noCurrent.map((p) => (p.index, p.label != null)), [
        (1, true),
        (0, false),
      ]);
    },
  );

  test('city labels keep clear of site pips and labels', () {
    final layer = SiteLayer(standardSites, [
      site('KTBW'),
      site('TTPA', network: SiteNetwork.tdwr),
    ], positions([(0, 0), (100, -100)]));
    addTearDown(layer.dispose);
    expect(layer.current, 0, reason: 'the site at the radar');
    final ktbwLabel = layer.place(geometry, canvas).first.label!;
    final cities = placeCities(
      cities: const [
        // Its label would start inside KTBW's.
        CityPoint(name: 'Clearwater', dxKm: 12, dyKm: 0, population: 900000),
        // Its marker sits on TTPA's pip, its label right of it.
        CityPoint(name: 'Brandon', dxKm: 80, dyKm: -100, population: 800000),
        CityPoint(name: 'Far away', dxKm: 150, dyKm: 150, population: 700000),
      ],
      geometry: geometry,
      canvasSize: canvas,
      labelSize: (_) => const Size(60, 12),
      occupied: layer.occupied(geometry, canvas),
    );
    expect(ktbwLabel.left, lessThan(62));
    expect(cities.map((c) => c.label == null), [true, true, false]);
  });

  test('a tap resolves to the site under it through screen → km → lat/lon', () {
    final lookup = FakeSiteLookup(
      [site('KTBW'), site('KTLX')],
      [(0, 0), (120, 80)],
    );
    final pip = geometry.kmToScreen(120, 80);
    int? at(Offset p, {List<SitePlacement> placements = const []}) => siteAt(
      p,
      geometry: geometry,
      siteLat: FakeSiteLookup.lat0,
      siteLon: FakeSiteLookup.lon0,
      placements: placements,
      lookup: lookup,
    );
    expect(at(pip), 1);
    expect(lookup.unprojected.last, (
      120.0,
      80.0,
    ), reason: 'the tap went through screenToKm');
    expect(at(pip + const Offset(10, 5)), 1, reason: 'within 16 px');
    expect(
      at(pip + const Offset(30, 0)),
      isNull,
      reason: '30 px away is nothing',
    );

    // A tap on a placed label picks its site, however far from the pip...
    final label = Rect.fromLTWH(pip.dx + 8.5, pip.dy - 7, 40, 14);
    final placements = [
      SitePlacement(1, pip, label),
      SitePlacement(0, label.center, null),
    ];
    expect(
      at(label.centerRight - const Offset(2, 0), placements: placements),
      1,
    );
    // ...but a pip under the label wins.
    expect(at(label.center + const Offset(1, 1), placements: placements), 0);
  });

  testWidgets('S toggles the site layer', (tester) async {
    final picker = FakePicker();
    await tester.pumpWidget(
      SitePickerScope(
        picker: picker,
        child: RadarInfoShortcuts(
          config: ValueNotifier(defaultAnnotationConfigForTest),
          child: const SizedBox(),
        ),
      ),
    );
    await tester.sendKeyEvent(LogicalKeyboardKey.keyS);
    expect(picker.sitesVisible, isFalse);
    await tester.sendKeyEvent(LogicalKeyboardKey.keyS);
    expect(picker.sitesVisible, isTrue);
  });

  test('tooltip text', () {
    final tlx = RadarSiteInfo(
      icao: 'KTLX',
      network: SiteNetwork.wsr88D,
      name: 'Oklahoma City',
      state: 'OK',
      latDeg: 35.333,
      lonDeg: -97.278,
      elevationFt: 1277,
    );
    expect(siteDescription(tlx), 'KTLX · Oklahoma City, OK · WSR-88D');
    expect(formatLatLon(35.333, -97.278), '35.33°N 97.28°W');
    expect(formatLatLon(-13.45, 144.81), '13.45°S 144.81°E');
    expect(networkName(SiteNetwork.tdwr), 'TDWR');
  });
}

/// The overlay config without FFI (`defaultAnnotationConfig` is Rust).
const defaultAnnotationConfigForTest = AnnotationConfig(
  time: TimeDisplay.utc,
  velocityUnits: VelocityUnits.knots,
  showSite: true,
  showTimes: true,
  showProduct: true,
  showLegend: true,
  showSails: false,
);
