import 'package:flutter/widgets.dart';

/// The single km ↔ screen mapping shared by the radar shader and every overlay.
///
/// At identity view the radar sits at the canvas centre and `maxRangeKm`
/// reaches half the canvas's shorter side. The view matrix (from a
/// `TransformationController`) then scales and pans that base mapping:
///
/// ```text
/// screen = origin + (x_km, −y_km) · pxPerKm
/// origin = view · canvasCentre,   pxPerKm = viewScale · basePxPerKm
/// ```
///
/// Both painters derive their numbers from this class, so radials and map
/// lines cannot drift apart at any zoom or pan.
@immutable
class RadarGeometry {
  const RadarGeometry({
    required this.origin,
    required this.pxPerKm,
    required this.maxRangeKm,
    this.zoom = 1.0,
  });

  /// Builds the mapping for a canvas of [size] under [view].
  ///
  /// [view] must be a uniform scale plus translation (what `InteractiveViewer`
  /// produces); rotation and skew are rejected in debug builds.
  factory RadarGeometry.fromView(Size size, double maxRangeKm, Matrix4 view) {
    assert(
      view.entry(0, 1) == 0 &&
          view.entry(1, 0) == 0 &&
          view.entry(0, 0) == view.entry(1, 1),
      'RadarGeometry supports uniform scale + translation only: $view',
    );
    final scale = view.entry(0, 0);
    final centre = size.center(Offset.zero);
    return RadarGeometry(
      origin: Offset(
        centre.dx * scale + view.entry(0, 3),
        centre.dy * scale + view.entry(1, 3),
      ),
      pxPerKm: scale * size.shortestSide / 2 / maxRangeKm,
      maxRangeKm: maxRangeKm,
      zoom: scale,
    );
  }

  /// Screen position of the radar site, logical pixels.
  final Offset origin;

  /// Logical pixels per kilometre, zoom included.
  final double pxPerKm;

  /// Range of the outermost bin.
  final double maxRangeKm;

  /// View scale relative to the full-range view (1 = whole radar visible).
  final double zoom;

  /// [pxPerKm] at zoom 1 for the same canvas.
  double get basePxPerKm => pxPerKm / zoom;

  /// Screen radius of the range circle.
  double get rangeRadiusPx => maxRangeKm * pxPerKm;

  /// Radar-relative km (x east, y north) → screen point.
  Offset kmToScreen(double xKm, double yKm) =>
      Offset(origin.dx + xKm * pxPerKm, origin.dy - yKm * pxPerKm);

  /// Screen point → radar-relative km (x east, y north).
  (double, double) screenToKm(Offset p) =>
      ((p.dx - origin.dx) / pxPerKm, (origin.dy - p.dy) / pxPerKm);

  /// The same view for a map whose (0, 0) lies [offsetKm] (x east, y north)
  /// from the radar: a map projected around the site table's position of a
  /// radar, up to ~120 m from the one its products give. Over so short a
  /// distance the two projections differ by this shift alone, to within a
  /// few metres.
  RadarGeometry shiftedKm(Offset offsetKm) => offsetKm == Offset.zero
      ? this
      : RadarGeometry(
          origin: kmToScreen(offsetKm.dx, offsetKm.dy),
          pxPerKm: pxPerKm,
          maxRangeKm: maxRangeKm,
          zoom: zoom,
        );

  /// Makes subsequent drawing on [canvas] use km coordinates (y north).
  /// Stroke widths drawn after this are in km; divide by [pxPerKm] for pixels.
  void applyKmTransform(Canvas canvas) {
    canvas.translate(origin.dx, origin.dy);
    canvas.scale(pxPerKm, -pxPerKm);
  }
}
