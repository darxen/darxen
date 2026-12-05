import 'dart:math' as math;

import '../widgets/map_sources.dart';
import '../widgets/radar_viewport.dart' show standardCities;
import 'rust/api/overlay.dart';
import 'rust/api/sites.dart' as bridge;
import 'rust/api/sites.dart' show GeoPoint, RadarSiteInfo, SiteMatchInfo;

export 'rust/api/overlay.dart' show CityMatch;
export 'rust/api/sites.dart'
    show GeoPoint, RadarSiteInfo, SiteMatchInfo, SiteMatchReason, SiteNetwork;

/// Great-circle distance on a 6371 km sphere, as `geo::LatLon::distance_km`.
double distanceKm(double lat1, double lon1, double lat2, double lon2) {
  double rad(double d) => d * math.pi / 180;
  final dp = rad(lat2 - lat1);
  final dl = rad(lon2 - lon1);
  final a =
      math.pow(math.sin(dp / 2), 2) +
      math.cos(rad(lat1)) * math.cos(rad(lat2)) * math.pow(math.sin(dl / 2), 2);
  return 2 * 6371 * math.asin(math.min(1, math.sqrt(a)));
}

/// Finding radar sites: the Rust site table and search ([FfiSiteDirectory])
/// in the app, a fake in tests.
abstract interface class SiteDirectory {
  /// Every site; [SiteMatchInfo.index] indexes it.
  List<RadarSiteInfo> get sites;

  /// The site with id [icao] (any case).
  RadarSiteInfo? byIcao(String icao);

  /// The radar to pick automatically for a position: the nearest WSR-88D
  /// unless a TDWR is more than 150 km closer.
  RadarSiteInfo? nearestPreferring(double lat, double lon);

  /// The nearest radar of either network.
  RadarSiteInfo? nearest(double lat, double lon);

  /// Sites for a query (id, place, state, ZIP; or empty with [near]).
  List<SiteMatchInfo> search(String query, {GeoPoint? near, int limit = 20});

  /// Cities over 10,000 people whose name starts with [prefix], largest
  /// first.
  Future<List<CityMatch>> findCities(String prefix, {int limit = 5});
}

/// [SiteDirectory] over the bridge (`api/sites.rs`) and the bundled cities.
class FfiSiteDirectory implements SiteDirectory {
  const FfiSiteDirectory();

  static List<RadarSiteInfo>? _sites;

  @override
  List<RadarSiteInfo> get sites =>
      _sites ??= List.unmodifiable(bridge.radarSites());

  @override
  RadarSiteInfo? byIcao(String icao) {
    final id = icao.trim().toUpperCase();
    return sites.where((s) => s.icao == id).firstOrNull;
  }

  @override
  RadarSiteInfo? nearestPreferring(double lat, double lon) {
    final i = bridge.nearestSitePreferring(lat: lat, lon: lon);
    return i == null ? null : sites[i];
  }

  @override
  RadarSiteInfo? nearest(double lat, double lon) {
    final i = bridge.nearestSite(lat: lat, lon: lon, maxKm: 20000);
    return i == null ? null : sites[i];
  }

  @override
  List<SiteMatchInfo> search(String query, {GeoPoint? near, int limit = 20}) =>
      bridge.searchSites(
        query: query,
        nearLat: near?.latDeg,
        nearLon: near?.lonDeg,
        limit: limit,
      );

  @override
  Future<List<CityMatch>> findCities(String prefix, {int limit = 5}) async {
    if (prefix.trim().length < 3) return const [];
    final source = await MapSources.points(
      standardCities.shpAsset,
      standardCities.dbfAsset,
    );
    return source.findCities(prefix: prefix, limit: limit);
  }
}
