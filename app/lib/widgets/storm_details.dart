import 'dart:math' as math;
import 'dart:typed_data';

import 'package:material_ui/material_ui.dart';

import '../src/rust/api/overlay.dart' show CityPoint;
import '../src/rust/api/storms.dart';
import '../src/storm_feed.dart';

/// A forecast track passing this close to a city (km) arrives near it.
const kArrivalRadiusKm = 5.0;

/// How far ahead [arrivalNear] looks, minutes.
const kArrivalHorizonMin = 60;

/// `NE`, `SSW`, …: the 16-point compass name of a bearing.
String compassPoint(double deg) {
  const names = [
    'N',
    'NNE',
    'NE',
    'ENE',
    'E',
    'ESE',
    'SE',
    'SSE',
    'S',
    'SSW',
    'SW',
    'WSW',
    'W',
    'WNW',
    'NW',
    'NNW',
  ];
  return names[((deg % 360) / 22.5).round() % 16];
}

/// The first city a cell's forecast track passes within [kArrivalRadiusKm]
/// of, in the next [kArrivalHorizonMin] minutes, and when (minutes from
/// the scan; 0: over it now). Positions are 15 minutes apart; the largest
/// city wins when several are as close in time.
(String, int)? arrivalNear(
  double xKm,
  double yKm,
  Float32List forecast,
  List<CityPoint> cities,
) {
  if (cities.isEmpty) return null;
  final track = [
    (xKm, yKm),
    for (var i = 0; i + 1 < forecast.length; i += 2)
      (forecast[i], forecast[i + 1]),
  ];
  final last = math.min(kArrivalHorizonMin, (track.length - 1) * 15);
  for (var minute = 0; minute <= last; minute++) {
    final step = math.min(minute ~/ 15, track.length - 2);
    final (x, y) = track.length == 1
        ? track[0]
        : (
            track[step].$1 +
                (track[step + 1].$1 - track[step].$1) *
                    (minute - step * 15) /
                    15,
            track[step].$2 +
                (track[step + 1].$2 - track[step].$2) *
                    (minute - step * 15) /
                    15,
          );
    CityPoint? best;
    for (final c in cities) {
      final d = math.sqrt(math.pow(c.dxKm - x, 2) + math.pow(c.dyKm - y, 2));
      if (d <= kArrivalRadiusKm &&
          (best == null || c.population > best.population))
        best = c;
    }
    if (best != null) return (best.name, minute);
  }
  return null;
}

/// The facts about a storm: where it is and goes, hail, rotation.
List<String> stormFacts(
  StormCellDto cell, {
  String? site,
  List<CityPoint> cities = const [],
}) {
  final from = site == null ? '' : ' from $site';
  final facts = [
    '${cell.azimuthDeg.round()}° / ${cell.rangeNmi.round()} nmi$from',
  ];
  final (dir, kts) = (cell.movementFromDeg, cell.movementKts);
  if (dir != null && kts != null) {
    final toward = (dir + 180) % 360;
    facts.add(
      'Moving ${compassPoint(toward)} (${toward.round()}°) at ${kts.round()} kt',
    );
  } else {
    facts.add('New cell: no track yet');
  }
  final arrival = arrivalNear(cell.xKm, cell.yKm, cell.forecast, cities);
  if (arrival != null) {
    final (city, minutes) = arrival;
    facts.add(
      minutes == 0 ? 'Over $city now' : 'Arrives near $city in $minutes min',
    );
  }
  String pct(int? p) => p == null ? 'unknown' : '$p %';
  if (cell.poh != null || cell.posh != null) {
    final size = cell.maxHailIn;
    facts.add(
      'Hail ${pct(cell.poh)} · severe ${pct(cell.posh)}${size != null && size > 0 ? ' · up to $size in' : ''}',
    );
  }
  facts.addAll(cell.mesos.map(mesoFact));
  facts.addAll(
    cell.tvs.map(
      (t) => t.elevated ? 'Elevated TVS' : 'Tornado vortex signature (TVS)',
    ),
  );
  return facts;
}

/// `Mesocyclone 992: rank 10, low based`.
String mesoFact(StormMesoDto m) {
  final id = m.circId == null ? '' : ' ${m.circId}';
  final rank = m.rank == null ? '' : ': rank ${m.rank}';
  return 'Mesocyclone$id$rank${m.strong ? ', low based' : ''}';
}

/// Opens [StormDetailsSheet] (when there is a navigator: not on the car
/// display).
Future<void> showStormDetails(
  BuildContext context,
  StormHit hit, {
  String? site,
  List<CityPoint> cities = const [],
}) async {
  if (Navigator.maybeOf(context) == null) return;
  await showModalBottomSheet<void>(
    context: context,
    isScrollControlled: true,
    useSafeArea: true,
    backgroundColor: const Color(0xFF181C20),
    constraints: BoxConstraints(
      maxHeight: MediaQuery.sizeOf(context).height * 0.8,
      maxWidth: 720,
    ),
    builder: (context) => Theme(
      data: ThemeData.dark(),
      child: StormDetailsSheet(hit: hit, site: site, cities: cities),
    ),
  );
}

/// A storm cell's ID, position, movement, nearest arrival, hail and
/// rotation, then each product's table rows about it, verbatim and
/// selectable. A mesocyclone in no cell shows what is known of it.
class StormDetailsSheet extends StatelessWidget {
  const StormDetailsSheet({
    super.key,
    required this.hit,
    this.site,
    this.cities = const [],
  });

  final StormHit hit;
  final String? site;
  final List<CityPoint> cities;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final cell = hit.cell;
    final meso = hit.meso;
    final title = cell != null
        ? 'Storm ${cell.id}'
        : 'Mesocyclone ${meso?.circId ?? ''}'.trim();
    final facts = cell != null
        ? stormFacts(cell, site: site, cities: cities)
        : [if (meso != null) mesoFact(meso)];
    final mono = theme.textTheme.bodySmall?.copyWith(
      fontFamily: 'NotoSansMono',
      fontSize: 11,
    );
    return SafeArea(
      child: Padding(
        key: const Key('stormDetails'),
        padding: const EdgeInsets.fromLTRB(16, 12, 16, 16),
        child: SingleChildScrollView(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            mainAxisSize: MainAxisSize.min,
            children: [
              Text(title, style: theme.textTheme.titleMedium),
              const SizedBox(height: 8),
              for (final fact in facts)
                Text(fact, style: theme.textTheme.bodyMedium),
              for (final table in cell?.tables ?? const <StormTableDto>[]) ...[
                const SizedBox(height: 12),
                Text(table.title, style: theme.textTheme.labelLarge),
                const SizedBox(height: 4),
                SingleChildScrollView(
                  scrollDirection: Axis.horizontal,
                  child: SelectableText(
                    [...table.header, ...table.rows].join('\n'),
                    style: mono,
                  ),
                ),
              ],
            ],
          ),
        ),
      ),
    );
  }
}
