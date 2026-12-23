import 'dart:math' as math;

import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart';

import '../src/clock.dart';
import '../src/rust/api/sites.dart';
import '../src/rust/api/sites.dart' as bridge show projectPoint, unproject;
import 'city_painter.dart' show RectGrid;
import 'radar_geometry.dart';

/// How radar sites are drawn: square cyan pips for WSR-88D, diamonds for
/// TDWR, each with a bold label to its right. They are drawn at every zoom
/// and win label space over cities.
@immutable
class SiteStyle {
  const SiteStyle({
    this.wsr88dColor = const Color(0xFF00D8FF),
    this.tdwrColor = const Color(0xFF7FE0C8),
    this.currentColor = const Color(0xFFFFFFFF),
    this.outlineColor = const Color(0xFF101418),
    this.pipSize = 7.0,
    this.outlineWidth = 1.5,
    this.currentRingDiameter = 10.0,
    this.fontSize = 12.5,
    this.labelGap = 5.0,
  });

  final Color wsr88dColor;
  final Color tdwrColor;

  /// The site on screen: its ring and label.
  final Color currentColor;
  final Color outlineColor;

  /// Pip width (and height), logical pixels.
  final double pipSize;
  final double outlineWidth;

  /// Diameter of the ring around the current site's pip, logical pixels
  /// (measured to the ring's inner edge, so it clears the outlined pip).
  final double currentRingDiameter;
  final double fontSize;

  /// Gap between a pip's right edge and its label.
  final double labelGap;

  Color colorFor(SiteNetwork network) =>
      network == SiteNetwork.tdwr ? tdwrColor : wsr88dColor;

  TextStyle labelStyle(Color color, {bool hovered = false}) => TextStyle(
    color: hovered ? Color.lerp(color, const Color(0xFFFFFFFF), 0.55) : color,
    fontSize: fontSize,
    fontWeight: FontWeight.bold,
    shadows: const [Shadow(color: Color(0xFF000000), blurRadius: 2)],
    decoration: hovered ? TextDecoration.underline : null,
    decorationColor: color,
  );

  @override
  bool operator ==(Object other) =>
      other is SiteStyle &&
      other.wsr88dColor == wsr88dColor &&
      other.tdwrColor == tdwrColor &&
      other.currentColor == currentColor &&
      other.outlineColor == outlineColor &&
      other.pipSize == pipSize &&
      other.outlineWidth == outlineWidth &&
      other.currentRingDiameter == currentRingDiameter &&
      other.fontSize == fontSize &&
      other.labelGap == labelGap;

  @override
  int get hashCode => Object.hash(
    wsr88dColor,
    tdwrColor,
    currentColor,
    outlineColor,
    pipSize,
    outlineWidth,
    currentRingDiameter,
    fontSize,
    labelGap,
  );
}

/// The site layer of the standard map stack, above cities.
const standardSites = SiteStyle();

/// The site table and its projections: the bridge in the app, a fake in
/// tests.
abstract interface class SiteLookup {
  /// Every site, in the order the other calls index.
  List<RadarSiteInfo> get sites;

  /// `[dx, dy]` km per site around the radar at (`siteLat`, `siteLon`);
  /// `NaN` for sites past the map's hemisphere.
  Float32List project(double siteLat, double siteLon);

  /// Where (`lat`, `lon`) falls around the radar, km east and north.
  (double, double) projectPoint(
    double siteLat,
    double siteLon,
    double lat,
    double lon,
  );

  /// The position `xKm` east, `yKm` north of the radar.
  GeoPoint unproject(double siteLat, double siteLon, double xKm, double yKm);

  /// Index of the site nearest (`lat`, `lon`) within [maxKm].
  int? nearest(double lat, double lon, double maxKm);
}

/// [SiteLookup] through the Rust bridge (`api/sites.rs`).
class FfiSiteLookup implements SiteLookup {
  const FfiSiteLookup();

  static List<RadarSiteInfo>? _sites;

  @override
  List<RadarSiteInfo> get sites => _sites ??= List.unmodifiable(radarSites());

  @override
  Float32List project(double siteLat, double siteLon) =>
      projectSites(siteLat: siteLat, siteLon: siteLon);

  @override
  (double, double) projectPoint(
    double siteLat,
    double siteLon,
    double lat,
    double lon,
  ) => bridge.projectPoint(
    siteLat: siteLat,
    siteLon: siteLon,
    lat: lat,
    lon: lon,
  );

  @override
  GeoPoint unproject(double siteLat, double siteLon, double xKm, double yKm) =>
      bridge.unproject(siteLat: siteLat, siteLon: siteLon, xKm: xKm, yKm: yKm);

  @override
  int? nearest(double lat, double lon, double maxKm) =>
      nearestSite(lat: lat, lon: lon, maxKm: maxKm);
}

/// Only some of [inner]'s sites: an archive replay's national map, where
/// just the event's radars have data.
class SubsetSiteLookup implements SiteLookup {
  SubsetSiteLookup(this.inner, Iterable<String> icaos)
    : _indices = _indicesOf(inner, icaos);

  final SiteLookup inner;

  /// Indices into [inner]'s sites, in its order.
  final List<int> _indices;

  static List<int> _indicesOf(SiteLookup inner, Iterable<String> icaos) {
    final wanted = {for (final i in icaos) i.toUpperCase()};
    return [
      for (final (i, site) in inner.sites.indexed)
        if (wanted.contains(site.icao.toUpperCase())) i,
    ];
  }

  @override
  late final List<RadarSiteInfo> sites = List.unmodifiable([
    for (final i in _indices) inner.sites[i],
  ]);

  @override
  Float32List project(double siteLat, double siteLon) {
    final all = inner.project(siteLat, siteLon);
    final out = Float32List(2 * _indices.length);
    for (final (j, i) in _indices.indexed) {
      out[2 * j] = all[2 * i];
      out[2 * j + 1] = all[2 * i + 1];
    }
    return out;
  }

  @override
  (double, double) projectPoint(
    double siteLat,
    double siteLon,
    double lat,
    double lon,
  ) => inner.projectPoint(siteLat, siteLon, lat, lon);

  @override
  GeoPoint unproject(double siteLat, double siteLon, double xKm, double yKm) =>
      inner.unproject(siteLat, siteLon, xKm, yKm);

  /// The nearest of these sites within [maxKm] (great-circle distance).
  @override
  int? nearest(double lat, double lon, double maxKm) {
    int? best;
    var bestKm = maxKm;
    for (final (j, site) in sites.indexed) {
      final km = greatCircleKm(lat, lon, site.latDeg, site.lonDeg);
      if (km <= bestKm) (best, bestKm) = (j, km);
    }
    return best;
  }
}

/// The great-circle distance between two points, km.
double greatCircleKm(double lat1, double lon1, double lat2, double lon2) {
  double rad(double d) => d * math.pi / 180;
  final a =
      math.pow(math.sin(rad(lat2 - lat1) / 2), 2) +
      math.cos(rad(lat1)) *
          math.cos(rad(lat2)) *
          math.pow(math.sin(rad(lon2 - lon1) / 2), 2);
  return 2 * 6371 * math.asin(math.min(1, math.sqrt(a)));
}

/// `WSR-88D` or `TDWR`.
String networkName(SiteNetwork network) =>
    network == SiteNetwork.tdwr ? 'TDWR' : 'WSR-88D';

/// `KTLX · Oklahoma City, OK · WSR-88D`.
String siteDescription(RadarSiteInfo site) {
  final place = site.state.isEmpty ? site.name : '${site.name}, ${site.state}';
  return '${site.icao} · $place · ${networkName(site.network)}';
}

/// `35.33°N 97.28°W`.
String formatLatLon(double lat, double lon) =>
    '${lat.abs().toStringAsFixed(2)}°${lat >= 0 ? 'N' : 'S'} '
    '${lon.abs().toStringAsFixed(2)}°${lon >= 0 ? 'E' : 'W'}';

/// Where one site is drawn this frame.
@immutable
class SitePlacement {
  const SitePlacement(this.index, this.pip, this.label);

  /// Index into the site table.
  final int index;

  /// Pip centre, screen coordinates.
  final Offset pip;

  /// Label box, or `null` when it would overlap a label placed earlier.
  final Rect? label;

  /// The pip's box for a pip of [size].
  Rect pipRect(double size) =>
      Rect.fromCenter(center: pip, width: size, height: size);
}

/// Chooses which sites get labels: the [current] site first, then the rest
/// by distance from the canvas centre, so the sites nearest the middle of
/// the view win. A label that would overlap one already placed, or cover
/// another site's pip, is dropped; its pip still draws (and can be
/// clicked). The current site's label is always placed. Sites off the
/// canvas, or past the map's hemisphere (`NaN` in [positions]), are skipped.
List<SitePlacement> placeSites({
  required Float32List positions,
  required int? current,
  required RadarGeometry geometry,
  required Size canvasSize,
  required Size Function(int index) labelSize,
  double labelGap = 5.0,
  double pipSize = 7.0,
}) {
  final visible = (Offset.zero & canvasSize).inflate(pipSize);
  final centre = canvasSize.center(Offset.zero);
  final onScreen = <(int, Offset, double)>[];
  for (var i = 0; i < positions.length ~/ 2; i++) {
    final x = positions[2 * i], y = positions[2 * i + 1];
    if (x.isNaN || y.isNaN) continue;
    final pip = geometry.kmToScreen(x, y);
    if (!visible.contains(pip)) continue;
    final rank = i == current ? -1.0 : (pip - centre).distanceSquared;
    onScreen.add((i, pip, rank));
  }
  onScreen.sort((a, b) => a.$3.compareTo(b.$3));

  final pips = RectGrid();
  for (final (_, pip, _) in onScreen) {
    pips.add(Rect.fromCenter(center: pip, width: pipSize, height: pipSize));
  }
  final placed = RectGrid();
  return [
    for (final (i, pip, _) in onScreen)
      () {
        final size = labelSize(i);
        final box = Rect.fromLTWH(
          pip.dx + pipSize / 2 + labelGap,
          pip.dy - size.height / 2,
          size.width,
          size.height,
        );
        if (i != current &&
            (placed.overlapsAny(box) || pips.overlapsAny(box))) {
          return SitePlacement(i, pip, null);
        }
        placed.add(box);
        return SitePlacement(i, pip, box);
      }(),
  ];
}

/// The site under screen [point]: a drawn pip within [pipHitPx] (the
/// nearest), else a placed label containing it, else the site nearest the
/// map position under it (screen → km → lat/lon) within [hitRadiusPx].
int? siteAt(
  Offset point, {
  required RadarGeometry geometry,
  required double siteLat,
  required double siteLon,
  required List<SitePlacement> placements,
  required SiteLookup lookup,
  double pipHitPx = 6,
  double hitRadiusPx = 16,
}) {
  int? onPip;
  var best = pipHitPx * pipHitPx;
  for (final p in placements) {
    final d = (p.pip - point).distanceSquared;
    if (d <= best) (onPip, best) = (p.index, d);
  }
  if (onPip != null) return onPip;
  for (final p in placements) {
    if (p.label?.contains(point) ?? false) return p.index;
  }
  final (x, y) = geometry.screenToKm(point);
  final at = lookup.unproject(siteLat, siteLon, x, y);
  return lookup.nearest(at.latDeg, at.lonDeg, hitRadiusPx / geometry.pxPerKm);
}

/// The site table projected around one radar, and its laid-out labels.
///
/// Built synchronously ([SiteLayer.load]: one FFI call); call [dispose] when
/// the layer is replaced.
class SiteLayer {
  SiteLayer(this.style, this.sites, this.positions)
    : current = _atOrigin(positions);

  factory SiteLayer.load(
    SiteStyle style, {
    required double siteLat,
    required double siteLon,
    SiteLookup lookup = const FfiSiteLookup(),
  }) => SiteLayer(style, lookup.sites, lookup.project(siteLat, siteLon));

  final SiteStyle style;
  final List<RadarSiteInfo> sites;

  /// `[dx, dy]` km per site (see [SiteLookup.project]).
  final Float32List positions;

  /// The listed site at the radar itself (within 3 km), if any.
  final int? current;

  static int? _atOrigin(Float32List positions) {
    int? best;
    var bestD = 3.0 * 3.0;
    for (var i = 0; i < positions.length ~/ 2; i++) {
      final d =
          positions[2 * i] * positions[2 * i] +
          positions[2 * i + 1] * positions[2 * i + 1];
      if (d <= bestD) {
        best = i;
        bestD = d;
      }
    }
    return best;
  }

  final Map<int, TextPainter> _labels = {};

  /// Site [i]'s label, laid out once per (site, hovered).
  TextPainter label(int i, {bool hovered = false}) => _labels.putIfAbsent(
    2 * i + (hovered ? 1 : 0),
    () => TextPainter(
      text: TextSpan(
        text: sites[i].icao,
        style: style.labelStyle(
          i == current ? style.currentColor : style.colorFor(sites[i].network),
          hovered: hovered,
        ),
      ),
      textDirection: TextDirection.ltr,
      maxLines: 1,
    )..layout(),
  );

  (Offset, double, Size)? _placedFor;
  List<SitePlacement> _placements = const [];

  /// [placeSites] for this view; repeated calls for the same view (the city
  /// and site painters both ask) reuse the result.
  List<SitePlacement> place(RadarGeometry geometry, Size size) {
    final key = (geometry.origin, geometry.pxPerKm, size);
    if (_placedFor != key) {
      _placedFor = key;
      _placements = placeSites(
        positions: positions,
        current: current,
        geometry: geometry,
        canvasSize: size,
        labelSize: (i) => label(i).size,
        labelGap: style.labelGap,
        pipSize: style.pipSize,
      );
    }
    return _placements;
  }

  /// The boxes city labels must avoid: every visible pip and site label.
  RectGrid occupied(RadarGeometry geometry, Size size) {
    final grid = RectGrid();
    for (final p in place(geometry, size)) {
      grid.add(p.pipRect(style.pipSize + 2 * style.outlineWidth));
      final label = p.label;
      if (label != null) grid.add(label);
    }
    return grid;
  }

  void dispose() {
    for (final painter in _labels.values) {
      painter.dispose();
    }
    _labels.clear();
  }
}

/// What the pointer is doing over the site layer: the hovered site (its
/// changes repaint the layer), and what was last drawn, for hit-testing.
class SiteInteraction extends ChangeNotifier {
  int? _hovered;

  /// The site under the mouse.
  int? get hovered => _hovered;
  set hovered(int? i) {
    if (i == _hovered) return;
    _hovered = i;
    notifyListeners();
  }

  /// The layer last painted and its placements (no notification: read on
  /// pointer events, after a paint).
  SiteLayer? layer;
  List<SitePlacement> placements = const [];
}

/// Which sites sent a notice in the last day, for the pips' `!` badges:
/// the app's site status feed.
abstract interface class SiteNotices implements Listenable {
  /// Whether [icao]'s newest notice is under a day old at [now] (epoch).
  bool hasRecentNotice(String icao, int now);
}

/// Badge colour: amber, apart from both pip colours and from warnings.
const kNoticeBadgeColor = Color(0xFFFFB020);

/// Draws the radar site pips and labels, and a `!` badge on the pips of
/// sites with a recent notice ([notices]). The pip keeps its colour: a
/// notice may as well say the radar is back.
class SitePainter extends CustomPainter {
  SitePainter({
    required this.layer,
    required this.maxRangeKm,
    this.view,
    this.mapOffsetKm = Offset.zero,
    this.interaction,
    this.notices,
  }) : super(repaint: Listenable.merge([view, interaction, notices]));

  final SiteLayer layer;
  final double maxRangeKm;
  final ValueListenable<Matrix4>? view;

  /// See [RadarGeometry.shiftedKm].
  final Offset mapOffsetKm;
  final SiteInteraction? interaction;
  final SiteNotices? notices;

  /// Where the badge of the pip at [pip] goes, and its radius, for [style].
  static (Offset, double) badgeAt(Offset pip, SiteStyle style) {
    final half = style.pipSize / 2;
    return (pip + Offset(half + 1.5, -half - 1.5), 4.5);
  }

  /// Paint calls so far, for tests that check which layers repaint.
  @visibleForTesting
  static int paintCount = 0;

  @override
  void paint(Canvas canvas, Size size) {
    paintCount++;
    final geometry = RadarGeometry.fromView(
      size,
      maxRangeKm,
      view?.value ?? Matrix4.identity(),
    ).shiftedKm(mapOffsetKm);
    final placements = layer.place(geometry, size);
    interaction
      ?..layer = layer
      ..placements = placements;
    final style = layer.style;
    final hovered = interaction?.hovered;
    final half = style.pipSize / 2;
    final fill = Paint();
    final outline = Paint()
      ..style = PaintingStyle.stroke
      ..strokeWidth = style.outlineWidth
      ..color = style.outlineColor;

    for (final p in placements) {
      final site = layer.sites[p.index];
      final pip = switch (site.network) {
        SiteNetwork.wsr88D => Path()..addRect(p.pipRect(style.pipSize)),
        // A diamond with the square's area reads as the same weight.
        SiteNetwork.tdwr => () {
          final r = half * math.sqrt2;
          return Path()
            ..moveTo(p.pip.dx, p.pip.dy - r)
            ..lineTo(p.pip.dx + r, p.pip.dy)
            ..lineTo(p.pip.dx, p.pip.dy + r)
            ..lineTo(p.pip.dx - r, p.pip.dy)
            ..close();
        }(),
      };
      canvas
        ..drawPath(pip, fill..color = style.colorFor(site.network))
        ..drawPath(pip, outline);
      if (p.index == layer.current) {
        final ring = Paint()
          ..style = PaintingStyle.stroke
          ..strokeWidth = 2;
        final radius = style.currentRingDiameter / 2 + 1;
        canvas
          ..drawCircle(
            p.pip,
            radius,
            ring
              ..color = style.outlineColor
              ..strokeWidth = 4,
          )
          ..drawCircle(
            p.pip,
            radius,
            ring
              ..color = style.currentColor
              ..strokeWidth = 2,
          );
      }
    }
    final notices = this.notices;
    if (notices != null) {
      final now = clock.now().millisecondsSinceEpoch ~/ 1000;
      for (final p in placements) {
        if (notices.hasRecentNotice(layer.sites[p.index].icao, now))
          _paintBadge(canvas, p.pip, style);
      }
    }
    for (final p in placements) {
      final box = p.label;
      if (box != null)
        layer
            .label(p.index, hovered: p.index == hovered)
            .paint(canvas, box.topLeft);
    }
  }

  /// An amber disc with a dark `!`, at the pip's top right.
  static void _paintBadge(Canvas canvas, Offset pip, SiteStyle style) {
    final (c, r) = badgeAt(pip, style);
    final dark = Paint()..color = style.outlineColor;
    canvas
      ..drawCircle(c, r + 1, dark)
      ..drawCircle(c, r, Paint()..color = kNoticeBadgeColor)
      ..drawLine(
        c + const Offset(0, -2.6),
        c + const Offset(0, 0.8),
        dark
          ..strokeWidth = 1.5
          ..strokeCap = StrokeCap.round,
      )
      ..drawCircle(
        c + const Offset(0, 2.4),
        0.85,
        Paint()..color = style.outlineColor,
      );
  }

  @override
  bool shouldRepaint(SitePainter oldDelegate) =>
      !identical(oldDelegate.layer, layer) ||
      oldDelegate.maxRangeKm != maxRangeKm ||
      oldDelegate.view != view ||
      oldDelegate.mapOffsetKm != mapOffsetKm ||
      oldDelegate.interaction != interaction ||
      oldDelegate.notices != notices;
}

/// Picks the radar site to show, and whether the site layer is drawn.
/// [RadarSourceController] in the app.
abstract interface class SitePicker implements Listenable {
  /// Whether the site layer is drawn (`S` toggles it).
  bool get sitesVisible;
  void toggleSites();

  /// The site shown or being switched to, upper case.
  String? get selectedSite;

  /// Switches the view to site [icao].
  void selectSite(String icao);
}

/// Makes a [SitePicker] available to the viewports below: clicking a site
/// selects it, and `S` toggles the layer.
class SitePickerScope extends InheritedNotifier<SitePicker> {
  const SitePickerScope({
    super.key,
    required SitePicker picker,
    required super.child,
  }) : super(notifier: picker);

  /// The picker, rebuilding [context] when it changes.
  static SitePicker? maybeOf(BuildContext context) =>
      context.dependOnInheritedWidgetOfExactType<SitePickerScope>()?.notifier;

  /// The picker, without a dependency (for event handlers).
  static SitePicker? read(BuildContext context) =>
      context.getInheritedWidgetOfExactType<SitePickerScope>()?.notifier;
}
