import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart';

import '../src/perf.dart';
import '../src/rust/api/overlay.dart';
import 'map_sources.dart';
import 'overlay_painter.dart' show packCell;
import 'radar_geometry.dart';
import 'site_layer.dart';

/// Bundled city point layer (`.shp` + `.dbf`) and how to draw it.
@immutable
class CityStyle {
  const CityStyle({
    required this.shpAsset,
    required this.dbfAsset,
    this.markerColor = const Color(0xFFFFFFFF),
    this.markerOutline = const Color(0xFF101418),
    this.markerDiameter = 4.0,
    this.labelStyle = const TextStyle(
      color: Color(0xFFF2F2F2),
      fontSize: 11,
      shadows: [Shadow(color: Color(0xFF000000), blurRadius: 2)],
    ),
    this.labelGap = 4.0,
  });

  final String shpAsset;
  final String dbfAsset;
  final Color markerColor;
  final Color markerOutline;

  /// Marker dot diameter in logical pixels.
  final double markerDiameter;
  final TextStyle labelStyle;

  /// Horizontal gap between marker and label, logical pixels.
  final double labelGap;

  @override
  bool operator ==(Object other) =>
      other is CityStyle &&
      other.shpAsset == shpAsset &&
      other.dbfAsset == dbfAsset &&
      other.markerColor == markerColor &&
      other.markerOutline == markerOutline &&
      other.markerDiameter == markerDiameter &&
      other.labelStyle == labelStyle &&
      other.labelGap == labelGap;

  @override
  int get hashCode => Object.hash(
    shpAsset,
    dbfAsset,
    markerColor,
    markerOutline,
    markerDiameter,
    labelStyle,
    labelGap,
  );
}

/// Below this scale (logical pixels per km, a multi-state view) only the
/// largest cities are drawn.
const wideViewPxPerKm = 0.15;

/// Minimum population (exclusive) shown at a view [zoom] and scale
/// [pxPerKm]: wider than [wideViewPxPerKm] only cities over 1,000,000;
/// otherwise below 3× zoom over 250,000, 3–10× over 50,000, above 10× all.
int minimumPopulationForView(double zoom, double pxPerKm) {
  if (pxPerKm < wideViewPxPerKm) return 1000000;
  if (zoom < 3) return 250000;
  if (zoom <= 10) return 50000;
  return -1;
}

/// Where one city is drawn this frame.
@immutable
class CityPlacement {
  const CityPlacement(this.index, this.marker, this.label);

  /// Index into the city list.
  final int index;

  /// Marker centre, screen coordinates.
  final Offset marker;

  /// Label box, or `null` when it would overlap a label already placed.
  final Rect? label;
}

/// Chooses the cities to draw and which of them get labels.
///
/// [cities] must be sorted by population, largest first (as `projectCities`
/// returns them): larger cities are placed first, so they win label space,
/// and the scan stops at the first city below the zoom's population cut-off.
/// Cities outside the canvas are skipped. A label is placed to the right of
/// its marker unless its box intersects a label placed earlier this frame
/// or a box in [occupied] (the radar sites' pips and labels, which win over
/// cities); the marker is drawn either way. [occupied] is added to.
List<CityPlacement> placeCities({
  required List<CityPoint> cities,
  required RadarGeometry geometry,
  required Size canvasSize,
  required Size Function(int index) labelSize,
  double labelGap = 4.0,
  RectGrid? occupied,
}) {
  final minimum = minimumPopulationForView(geometry.zoom, geometry.pxPerKm);
  final visible = Offset.zero & canvasSize;
  final placedLabels = occupied ?? RectGrid();
  final placements = <CityPlacement>[];

  for (var i = 0; i < cities.length; i++) {
    final city = cities[i];
    if (city.population <= minimum) break; // sorted: the rest are smaller
    final marker = geometry.kmToScreen(city.dxKm, city.dyKm);
    if (!visible.contains(marker)) continue;

    final size = labelSize(i);
    final box = Rect.fromLTWH(
      marker.dx + labelGap,
      marker.dy - size.height / 2,
      size.width,
      size.height,
    );
    if (placedLabels.overlapsAny(box)) {
      placements.add(CityPlacement(i, marker, null));
    } else {
      placedLabels.add(box);
      placements.add(CityPlacement(i, marker, box));
    }
  }
  return placements;
}

/// Uniform grid over placed label boxes so overlap tests touch only nearby
/// labels instead of every label placed so far.
class RectGrid {
  RectGrid([this.cell = 64]);

  final double cell;
  final Map<int, List<Rect>> _cells = {};

  Iterable<int> _keys(Rect r) sync* {
    final x0 = (r.left / cell).floor(), x1 = (r.right / cell).floor();
    final y0 = (r.top / cell).floor(), y1 = (r.bottom / cell).floor();
    for (var x = x0; x <= x1; x++) {
      for (var y = y0; y <= y1; y++) {
        yield packCell(x, y);
      }
    }
  }

  bool overlapsAny(Rect r) =>
      _keys(r)
          .any((k) => _cells[k]?.any((placed) => placed.overlaps(r)) ?? false);

  void add(Rect r) {
    for (final k in _keys(r)) {
      (_cells[k] ??= []).add(r);
    }
  }
}

/// Cities projected around one radar site, plus their laid-out labels.
///
/// Empty until [load]ed; listeners are told when the cities arrive.
///
/// Labels are laid out lazily, once per city, the first time it is visible;
/// call [dispose] when the layer is replaced.
class CityLayer extends ChangeNotifier {
  CityLayer(this.style, this._loadCities);

  /// [style]'s cities, projected in Rust around the given site.
  CityLayer.around(
    CityStyle style, {
    required double siteLat,
    required double siteLon,
    AssetBundle? bundle,
  }) : this(style, () async {
         final source = await MapSources.points(
           style.shpAsset,
           style.dbfAsset,
           bundle: bundle,
         );
         return source.projectCities(siteLat: siteLat, siteLon: siteLon);
       });

  final CityStyle style;
  final Future<List<CityPoint>> Function() _loadCities;

  /// Largest first.
  List<CityPoint> get cities => _cities ?? const [];
  List<CityPoint>? _cities;

  Future<void>? _loading;
  final RetryPause _retry = RetryPause();
  bool _disposed = false;

  /// Loads the cities, unless they are here or on their way. A failure is
  /// logged, and tried again when the layer is next painted after a while.
  Future<void> load() {
    if (_cities != null || _retry.isWaiting) return Future.value();
    return _loading ??= Perf.span('map', 'city_layer', _loadCities).then(
      (cities) {
        _loading = null;
        if (_disposed) return;
        _cities = cities;
        Perf.once('startup', 'map.first_cities');
        notifyListeners();
      },
      onError: (Object error) {
        _loading = null;
        _retry.failed();
        debugPrint('map: ${style.shpAsset}: $error');
      },
    );
  }

  /// Loads again after a failure.
  void _retryIfFailed() {
    if (_cities == null && _retry.hasFailed) load();
  }

  final Map<int, TextPainter> _labels = {};

  TextPainter label(int index) => _labels.putIfAbsent(
    index,
    () => TextPainter(
      text: TextSpan(text: cities[index].name, style: style.labelStyle),
      textDirection: TextDirection.ltr,
      maxLines: 1,
    )..layout(),
  );

  @override
  void dispose() {
    _disposed = true;
    for (final painter in _labels.values) {
      painter.dispose();
    }
    _labels.clear();
    super.dispose();
  }
}

/// Draws city markers (one batched `drawRawPoints` call) and decluttered labels.
///
/// With [sites], city labels keep clear of the radar sites' pips and labels.
class CityPainter extends CustomPainter {
  CityPainter({
    required this.layer,
    required this.maxRangeKm,
    this.view,
    this.mapOffsetKm = Offset.zero,
    this.sites,
  }) : super(repaint: Listenable.merge([view, layer]));

  final CityLayer layer;
  final double maxRangeKm;
  final ValueListenable<Matrix4>? view;

  /// See [RadarGeometry.shiftedKm].
  final Offset mapOffsetKm;
  final SiteLayer? sites;

  /// Paint calls so far, for tests that check which layers repaint.
  @visibleForTesting
  static int paintCount = 0;

  @override
  void paint(Canvas canvas, Size size) {
    paintCount++;
    layer._retryIfFailed();
    final geometry = RadarGeometry.fromView(
      size,
      maxRangeKm,
      view?.value ?? Matrix4.identity(),
    ).shiftedKm(mapOffsetKm);
    final style = layer.style;
    final placements = placeCities(
      cities: layer.cities,
      geometry: geometry,
      canvasSize: size,
      labelSize: (i) => layer.label(i).size,
      labelGap: style.labelGap,
      occupied: sites?.occupied(geometry, size),
    );
    if (placements.isEmpty) return;

    final points = Float32List(placements.length * 2);
    for (var i = 0; i < placements.length; i++) {
      points[2 * i] = placements[i].marker.dx;
      points[2 * i + 1] = placements[i].marker.dy;
    }
    final dot = Paint()
      ..style = PaintingStyle.stroke
      ..strokeCap = StrokeCap.round;
    canvas
      ..drawRawPoints(
        ui.PointMode.points,
        points,
        dot
          ..color = style.markerOutline
          ..strokeWidth = style.markerDiameter + 2,
      )
      ..drawRawPoints(
        ui.PointMode.points,
        points,
        dot
          ..color = style.markerColor
          ..strokeWidth = style.markerDiameter,
      );

    for (final placement in placements) {
      final box = placement.label;
      if (box != null) layer.label(placement.index).paint(canvas, box.topLeft);
    }
  }

  @override
  bool shouldRepaint(CityPainter oldDelegate) =>
      !identical(oldDelegate.layer, layer) ||
      oldDelegate.maxRangeKm != maxRangeKm ||
      oldDelegate.view != view ||
      oldDelegate.mapOffsetKm != mapOffsetKm ||
      !identical(oldDelegate.sites, sites);
}
