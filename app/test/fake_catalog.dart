import 'package:darxen/src/rust/api/products.dart';
import 'package:darxen/widgets/radar_source_controller.dart';

/// The four sites with tilts below 0.5° (`catalog::SUB_HALF_DEGREE_SITES`).
const subHalfDegreeSites = {'KFSX', 'KGJX', 'KMAX', 'KMSX'};

/// The Rust product catalogue without FFI: what `api/products.rs` answers
/// for WSR-88D sites (`K…`) and TDWRs (`T…`), with the same aliases.
class FakeCatalog implements ProductCatalog {
  static const _names = {
    Family.reflectivity: ('Reflectivity', 'BR', 'Q'),
    Family.velocity: ('Velocity', 'BV', 'U'),
    Family.stormRelativeVelocity: ('Storm-relative velocity', 'SRV', 'S'),
    Family.spectrumWidth: ('Spectrum width', 'SW', 'W'),
    Family.differentialReflectivity: ('Differential reflectivity', 'ZDR', 'X'),
    Family.correlationCoefficient: ('Correlation coefficient', 'CC', 'C'),
    Family.specificDifferentialPhase: (
      'Specific differential phase',
      'KDP',
      'K',
    ),
    Family.hydrometeorClass: ('Hydrometeor classification', 'HCA', 'H'),
    Family.compositeReflectivity: ('Composite reflectivity', 'CR', ''),
    Family.layerReflectivity: ('Layer reflectivity', 'LRM', ''),
    Family.echoTops: ('Echo tops', 'ET', ''),
    Family.vil: ('Vertically integrated liquid', 'VIL', ''),
    Family.precipitationRate: ('Precipitation rate', 'RATE', ''),
    Family.precipitation: ('Precipitation', 'PRECIP', ''),
  };

  /// The whole-volume products: family, tilt id, label, WSR-88D alias,
  /// and TDWR alias (`null` where TDWRs don't publish it). WSR-88Ds have
  /// the digital echo tops and VIL; TDWRs the legacy grids.
  static const _grids = [
    (Family.compositeReflectivity, '124', '124 nmi', 'NCR', 'NCR'),
    (Family.compositeReflectivity, '248', '248 nmi', 'NCZ', null),
    (Family.layerReflectivity, 'll', 'Low 0–24 kft', 'NLA', null),
    (Family.layerReflectivity, 'lm', 'Mid 24–33 kft', 'NML', null),
    (Family.layerReflectivity, 'lh', 'High 33–60 kft', 'NHL', null),
    (Family.echoTops, 'v', null, 'EET', 'NET'),
    (Family.vil, 'v', null, 'DVL', 'NVL'),
    (Family.precipitationRate, 'v', null, 'DPR', null),
    (Family.precipitation, '1h', '1 hour', 'DAA', null),
    (Family.precipitation, '3h', '3 hours', 'DU3', null),
    (Family.precipitation, '24h', '24 hours', 'DU6', null),
    (Family.precipitation, 'st', 'Storm total', 'DTA', null),
  ];

  /// The 3- and 24-hour precipitation update hourly and daily.
  static UpdatePeriod _updateOf(String tiltId) => switch (tiltId) {
    '3h' => UpdatePeriod.hourly,
    '24h' => UpdatePeriod.daily,
    _ => UpdatePeriod.volume,
  };

  static List<TiltInfo> _gridTilts(Family family, {required bool tdwr}) => [
    for (final (f, id, label, _, atTdwr) in _grids)
      if (f == family && (atTdwr != null || !tdwr))
        TiltInfo(
          id: id,
          label: label,
          hdAvailable: false,
          update: _updateOf(id),
        ),
  ];

  static List<ProductChoiceInfo> _gridChoices({required bool tdwr}) => [
    for (final f in [
      Family.compositeReflectivity,
      Family.layerReflectivity,
      Family.echoTops,
      Family.vil,
      Family.precipitationRate,
      Family.precipitation,
    ])
      if (_gridTilts(f, tdwr: tdwr).isNotEmpty)
        ProductChoiceInfo(
          family: f,
          tilts: _gridTilts(f, tdwr: tdwr),
        ),
  ];

  static const _wsrTilts = [
    ('0', 0.5),
    ('a', 0.9),
    ('1', 1.3),
    ('b', 1.8),
    ('2', 2.4),
    ('3', 3.1),
  ];
  static const _tdwrTilts = [('0', 0.3), ('1', 1.0), ('2', 2.7)];

  static TiltInfo _tilt((String, double) t, {bool hd = false}) => TiltInfo(
    id: t.$1,
    nominalDeg: t.$2,
    hdAvailable: hd,
    update: UpdatePeriod.volume,
  );

  /// The tilts with a super-resolution twin (`catalog::hd_variant`):
  /// WSR-88D reflectivity at all six, velocity at the lowest three.
  static bool _hdAt(Family family, String tiltId) => switch (family) {
    Family.reflectivity => true,
    Family.velocity => const ['0', 'a', '1'].contains(tiltId),
    _ => false,
  };

  /// HD aliases' last letter: `N0B`, `N1G`.
  static const _hdLetters = {Family.reflectivity: 'B', Family.velocity: 'G'};

  @override
  List<FamilyInfo> families() => [
    for (final f in Family.values)
      FamilyInfo(family: f, displayName: _names[f]!.$1, short: _names[f]!.$2),
  ];

  @override
  List<ProductChoiceInfo> availableProducts(String icao) {
    if (icao.startsWith('T')) {
      return [
        ProductChoiceInfo(
          family: Family.reflectivity,
          tilts: [
            ..._tdwrTilts.map(_tilt),
            const TiltInfo(
              id: 'lr',
              nominalDeg: 0.3,
              label: '225 nmi',
              hdAvailable: false,
              update: UpdatePeriod.volume,
            ),
          ],
        ),
        ProductChoiceInfo(
          family: Family.velocity,
          tilts: _tdwrTilts.map(_tilt).toList(),
        ),
        ..._gridChoices(tdwr: true),
      ];
    }
    final subHalf = subHalfDegreeSites.contains(icao.toUpperCase());
    return [
      for (final f in Family.values.where((f) => _names[f]!.$3.isNotEmpty))
        ProductChoiceInfo(
          family: f,
          tilts: switch (f) {
            Family.stormRelativeVelocity =>
              _wsrTilts
                  .where((t) => !['a', 'b'].contains(t.$1))
                  .map(_tilt)
                  .toList(),
            Family.spectrumWidth => [_tilt(_wsrTilts.first)],
            _ => [
              if (subHalf)
                for (final id in ['x', 'y', 'z'])
                  TiltInfo(
                    id: id,
                    hdAvailable: false,
                    update: UpdatePeriod.volume,
                  ),
              for (final t in _wsrTilts) _tilt(t, hd: _hdAt(f, t.$1)),
            ],
          },
        ),
      ..._gridChoices(tdwr: false),
    ];
  }

  @override
  String uriFor(String icao, Family family, String tiltId, {bool hd = false}) {
    if (hd) {
      if (icao.startsWith('T') || !_hdAt(family, tiltId))
        throw StateError('no HD');
      return 'live://$icao/N${tiltId.toUpperCase()}${_hdLetters[family]}';
    }
    final grid = _grids
        .where((g) => g.$1 == family && g.$2 == tiltId)
        .firstOrNull;
    if (grid != null) {
      if (!icao.startsWith('T')) return 'live://$icao/${grid.$4}';
      final alias = grid.$5;
      if (alias == null) throw StateError('not available from TDWR sites');
      return 'live://$icao/$alias';
    }
    if (icao.startsWith('T')) {
      if (family == Family.reflectivity)
        return 'live://$icao/${tiltId == 'lr' ? 'TZL' : 'TR$tiltId'}';
      if (family == Family.velocity) return 'live://$icao/TV$tiltId';
      throw StateError('not available from TDWR sites');
    }
    if (family == Family.spectrumWidth) return 'live://$icao/NSW';
    return 'live://$icao/N${tiltId.toUpperCase()}${_names[family]!.$3}';
  }

  @override
  ProductRef? productOf(String uri) {
    final parts = uri.replaceFirst('live://', '').toUpperCase().split('/');
    if (parts.length < 2) return null;
    final (site, product) = (parts[0], parts[1]);
    final grid = _grids
        .where((g) => g.$4 == product || g.$5 == product)
        .firstOrNull;
    if (grid != null)
      return ProductRef(
        site: site,
        family: grid.$1,
        tiltId: grid.$2,
        tdwr: site.startsWith('T'),
        hd: false,
      );
    if (site.startsWith('T')) {
      return switch (product) {
        'TZL' => ProductRef(
          site: site,
          family: Family.reflectivity,
          tiltId: 'lr',
          tdwr: true,
          hd: false,
        ),
        _ when product.startsWith('TR') => ProductRef(
          site: site,
          family: Family.reflectivity,
          tiltId: product.substring(2),
          tdwr: true,
          hd: false,
        ),
        _ when product.startsWith('TV') => ProductRef(
          site: site,
          family: Family.velocity,
          tiltId: product.substring(2),
          tdwr: true,
          hd: false,
        ),
        _ => null,
      };
    }
    if (product == 'NSW')
      return ProductRef(
        site: site,
        family: Family.spectrumWidth,
        tiltId: '0',
        tdwr: false,
        hd: false,
      );
    if (product.length != 3 || !product.startsWith('N')) return null;
    final hdFamily = _hdLetters.entries
        .where((e) => e.value == product[2])
        .firstOrNull
        ?.key;
    if (hdFamily != null)
      return ProductRef(
        site: site,
        family: hdFamily,
        tiltId: product[1].toLowerCase(),
        tdwr: false,
        hd: true,
      );
    final family = _names.entries
        .where((e) => e.value.$3.isNotEmpty && e.value.$3 == product[2])
        .firstOrNull
        ?.key;
    if (family == null) return null;
    return ProductRef(
      site: site,
      family: family,
      tiltId: product[1].toLowerCase(),
      tdwr: false,
      hd: false,
    );
  }
}
