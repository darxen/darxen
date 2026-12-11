import 'package:darxen/src/location_service.dart';
import 'package:darxen/src/site_directory.dart';

/// A [LocationService] whose answers the test sets.
class FakeLocationService implements LocationService {
  FakeLocationService({
    this.statusValue = LocationStatus.denied,
    this.requestResult = LocationStatus.granted,
    this.last,
    this.fix,
  });

  /// What [status] answers.
  LocationStatus statusValue;

  /// What [request] answers (and [statusValue] becomes).
  LocationStatus requestResult;
  Fix? last;

  /// What [current] answers.
  Fix? fix;
  int requests = 0;
  int currents = 0;

  @override
  Future<LocationStatus> status() async => statusValue;

  @override
  Future<LocationStatus> request() async {
    requests++;
    return statusValue = requestResult;
  }

  @override
  Future<Fix?> lastKnown() async => last;

  @override
  Future<Fix?> current() async {
    currents++;
    return fix;
  }

  int appSettingsOpened = 0;
  int locationSettingsOpened = 0;

  @override
  Future<void> openAppSettings() async => appSettingsOpened++;

  @override
  Future<void> openLocationSettings() async => locationSettingsOpened++;
}

RadarSiteInfo _site(
  String icao,
  SiteNetwork network,
  String name,
  String state,
  double lat,
  double lon,
) => RadarSiteInfo(
  icao: icao,
  network: network,
  name: name,
  state: state,
  latDeg: lat,
  lonDeg: lon,
  elevationFt: 0,
);

/// A few real sites, searched the way `sites::search` does.
class FakeSiteDirectory implements SiteDirectory {
  @override
  final List<RadarSiteInfo> sites = [
    _site('KAMX', SiteNetwork.wsr88D, 'Miami', 'FL', 25.611, -80.413),
    _site('KJAX', SiteNetwork.wsr88D, 'Jacksonville', 'FL', 30.4846, -81.7019),
    _site('KMLB', SiteNetwork.wsr88D, 'Melbourne', 'FL', 28.1133, -80.6542),
    _site('KSGF', SiteNetwork.wsr88D, 'Springfield', 'MO', 37.2352, -93.4006),
    _site('KTBW', SiteNetwork.wsr88D, 'Tampa', 'FL', 27.7055, -82.4017),
    _site('KTLX', SiteNetwork.wsr88D, 'Oklahoma City', 'OK', 35.3331, -97.2778),
    _site('TTPA', SiteNetwork.tdwr, 'Tampa', 'FL', 27.86, -82.518),
  ];

  static const zips = {
    '33612': (28.050827, -82.449573),
    '73069': (35.255972, -97.466786),
  };

  @override
  RadarSiteInfo? byIcao(String icao) =>
      sites.where((s) => s.icao == icao.toUpperCase()).firstOrNull;

  double _d(RadarSiteInfo s, double lat, double lon) =>
      distanceKm(lat, lon, s.latDeg, s.lonDeg);

  RadarSiteInfo? _nearestOf(
    Iterable<RadarSiteInfo> of,
    double lat,
    double lon,
  ) => of.isEmpty
      ? null
      : of.reduce((a, b) => _d(a, lat, lon) <= _d(b, lat, lon) ? a : b);

  @override
  RadarSiteInfo? nearest(double lat, double lon) => _nearestOf(sites, lat, lon);

  @override
  RadarSiteInfo? nearestPreferring(double lat, double lon) {
    final w = _nearestOf(
      sites.where((s) => s.network == SiteNetwork.wsr88D),
      lat,
      lon,
    );
    final t = _nearestOf(
      sites.where((s) => s.network == SiteNetwork.tdwr),
      lat,
      lon,
    );
    if (w == null) return t;
    if (t != null && _d(t, lat, lon) + 150 < _d(w, lat, lon)) return t;
    return w;
  }

  List<SiteMatchInfo> _nearby(
    double lat,
    double lon,
    SiteMatchReason reason,
    String detail,
    int limit,
  ) {
    final order = [...sites]
      ..sort((a, b) => _d(a, lat, lon).compareTo(_d(b, lat, lon)));
    return [
      for (final s in order.take(limit < 8 ? limit : 8))
        SiteMatchInfo(
          index: sites.indexOf(s),
          reason: reason,
          detail: detail,
          distanceKm: _d(s, lat, lon),
        ),
    ];
  }

  @override
  List<SiteMatchInfo> search(String query, {GeoPoint? near, int limit = 20}) {
    final q = query.trim().toUpperCase();
    if (q.isEmpty) {
      return near == null
          ? const []
          : _nearby(
              near.latDeg,
              near.lonDeg,
              SiteMatchReason.nearby,
              '',
              limit,
            );
    }
    if (RegExp(r'^\d{5}$').hasMatch(q)) {
      final z = zips[q];
      return z == null
          ? const []
          : _nearby(z.$1, z.$2, SiteMatchReason.zip, q, limit);
    }
    double? km(RadarSiteInfo s) =>
        near == null ? null : _d(s, near.latDeg, near.lonDeg);
    SiteMatchInfo m(RadarSiteInfo s, SiteMatchReason r) => SiteMatchInfo(
      index: sites.indexOf(s),
      reason: r,
      detail: '',
      distanceKm: km(s),
    );
    if (q.length == 2 && sites.any((s) => s.state == q)) {
      return [
        for (final s in sites.where((s) => s.state == q))
          m(s, SiteMatchReason.state),
      ].take(limit).toList();
    }
    return [
      for (final s in sites)
        if (s.icao == q || s.icao == 'K$q' || s.icao.startsWith(q))
          m(s, SiteMatchReason.icao),
      for (final s in sites)
        if (!(s.icao == q || s.icao == 'K$q' || s.icao.startsWith(q)) &&
            s.name.toUpperCase().contains(q))
          m(s, SiteMatchReason.name),
    ].take(limit).toList();
  }

  @override
  Future<List<CityMatch>> findCities(String prefix, {int limit = 5}) async {
    const cities = [
      CityMatch(
        name: 'Springfield',
        latDeg: 37.2090,
        lonDeg: -93.2923,
        population: 167000,
      ),
      CityMatch(
        name: 'Springfield',
        latDeg: 39.7817,
        lonDeg: -89.6501,
        population: 114000,
      ),
      CityMatch(
        name: 'Tampa',
        latDeg: 27.9506,
        lonDeg: -82.4572,
        population: 384000,
      ),
    ];
    final p = prefix.trim().toLowerCase();
    if (p.length < 3) return const [];
    return cities
        .where((c) => c.name.toLowerCase().startsWith(p))
        .take(limit)
        .toList();
  }
}
