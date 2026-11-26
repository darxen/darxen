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
    Family.specificDifferentialPhase: ('Specific differential phase', 'KDP', 'K'),
    Family.hydrometeorClass: ('Hydrometeor classification', 'HCA', 'H'),
  };

  static const _wsrTilts = [('0', 0.5), ('a', 0.9), ('1', 1.3), ('b', 1.8), ('2', 2.4), ('3', 3.1)];
  static const _tdwrTilts = [('0', 0.3), ('1', 1.0), ('2', 2.7)];

  static TiltInfo _tilt((String, double) t) => TiltInfo(id: t.$1, nominalDeg: t.$2, longRange: false);

  @override
  List<FamilyInfo> families() => [
    for (final f in Family.values) FamilyInfo(family: f, displayName: _names[f]!.$1, short: _names[f]!.$2),
  ];

  @override
  List<ProductChoiceInfo> availableProducts(String icao) {
    if (icao.startsWith('T')) {
      return [
        ProductChoiceInfo(
          family: Family.reflectivity,
          tilts: [
            ..._tdwrTilts.map(_tilt),
            const TiltInfo(id: 'lr', nominalDeg: 0.3, longRange: true),
          ],
        ),
        ProductChoiceInfo(family: Family.velocity, tilts: _tdwrTilts.map(_tilt).toList()),
      ];
    }
    final subHalf = subHalfDegreeSites.contains(icao.toUpperCase());
    return [
      for (final f in Family.values)
        ProductChoiceInfo(
          family: f,
          tilts: switch (f) {
            Family.stormRelativeVelocity => _wsrTilts.where((t) => !['a', 'b'].contains(t.$1)).map(_tilt).toList(),
            Family.spectrumWidth => [_tilt(_wsrTilts.first)],
            _ => [
              if (subHalf)
                for (final id in ['x', 'y', 'z']) TiltInfo(id: id, longRange: false),
              ..._wsrTilts.map(_tilt),
            ],
          },
        ),
    ];
  }

  @override
  String uriFor(String icao, Family family, String tiltId) {
    if (icao.startsWith('T')) {
      if (family == Family.reflectivity) return 'live://$icao/${tiltId == 'lr' ? 'TZL' : 'TR$tiltId'}';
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
    if (site.startsWith('T')) {
      return switch (product) {
        'TZL' => ProductRef(site: site, family: Family.reflectivity, tiltId: 'lr', tdwr: true),
        _ when product.startsWith('TR') =>
          ProductRef(site: site, family: Family.reflectivity, tiltId: product.substring(2), tdwr: true),
        _ when product.startsWith('TV') =>
          ProductRef(site: site, family: Family.velocity, tiltId: product.substring(2), tdwr: true),
        _ => null,
      };
    }
    if (product == 'NSW') return ProductRef(site: site, family: Family.spectrumWidth, tiltId: '0', tdwr: false);
    if (product.length != 3 || !product.startsWith('N')) return null;
    final family = _names.entries.where((e) => e.value.$3 == product[2]).firstOrNull?.key;
    if (family == null) return null;
    return ProductRef(site: site, family: family, tiltId: product[1].toLowerCase(), tdwr: false);
  }
}
