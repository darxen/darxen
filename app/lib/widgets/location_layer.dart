import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart';

import 'radar_geometry.dart';

/// The user's position on the map: km east and north of the map's centre
/// (the radar), and its uncertainty.
@immutable
class LocationMarker {
  const LocationMarker({
    required this.xKm,
    required this.yKm,
    this.accuracyKm = 0,
  });

  final double xKm;
  final double yKm;
  final double accuracyKm;

  @override
  bool operator ==(Object other) =>
      other is LocationMarker &&
      other.xKm == xKm &&
      other.yKm == yKm &&
      other.accuracyKm == accuracyKm;

  @override
  int get hashCode => Object.hash(xKm, yKm, accuracyKm);
}

/// The user's location and its uncertainty, as the app knows them, for the
/// map views below; and requests to bring it into view (the `G` key).
class LocationScope extends InheritedWidget {
  const LocationScope({
    super.key,
    required this.location,
    required this.recenter,
    required super.child,
  });

  /// Latitude, longitude and accuracy (m); `null` without a fix.
  final ValueListenable<({double lat, double lon, double accuracyM})?> location;

  /// Bumped to ask the map to centre the location.
  final ValueListenable<int> recenter;

  static LocationScope? maybeOf(BuildContext context) =>
      context.dependOnInheritedWidgetOfExactType<LocationScope>();

  @override
  bool updateShouldNotify(LocationScope oldWidget) =>
      location != oldWidget.location || recenter != oldWidget.recenter;
}

/// The location dot: 10 dp blue with a 2 dp white outline, and a
/// translucent accuracy circle (scaled with the map) when the fix is worse
/// than 1 km. Drawn above cities, below radar sites.
class LocationPainter extends CustomPainter {
  LocationPainter({required this.marker, required this.maxRangeKm, this.view})
    : super(repaint: view);

  static const dotColor = Color(0xFF4C9AFF);
  static const dotRadius = 5.0;
  static const outline = 2.0;

  /// Accuracy circles are drawn above this radius.
  static const minAccuracyKm = 1.0;

  final LocationMarker marker;
  final double maxRangeKm;
  final ValueListenable<Matrix4>? view;

  /// Where the dot is drawn on a canvas of [size].
  static Offset dotAt(
    LocationMarker marker,
    Size size,
    double maxRangeKm,
    Matrix4 view,
  ) => RadarGeometry.fromView(
    size,
    maxRangeKm,
    view,
  ).kmToScreen(marker.xKm, marker.yKm);

  /// The accuracy circle's radius on screen, px; 0 when not drawn.
  static double accuracyRadius(
    LocationMarker marker,
    Size size,
    double maxRangeKm,
    Matrix4 view,
  ) => marker.accuracyKm > minAccuracyKm
      ? marker.accuracyKm *
            RadarGeometry.fromView(size, maxRangeKm, view).pxPerKm
      : 0;

  @override
  void paint(Canvas canvas, Size size) {
    final matrix = view?.value ?? Matrix4.identity();
    final at = dotAt(marker, size, maxRangeKm, matrix);
    final ring = accuracyRadius(marker, size, maxRangeKm, matrix);
    if (ring > dotRadius) {
      canvas
        ..drawCircle(
          at,
          ring,
          Paint()..color = dotColor.withValues(alpha: 0.15),
        )
        ..drawCircle(
          at,
          ring,
          Paint()
            ..style = PaintingStyle.stroke
            ..strokeWidth = 1
            ..color = dotColor.withValues(alpha: 0.45),
        );
    }
    canvas
      ..drawCircle(
        at,
        dotRadius + outline,
        Paint()..color = const Color(0xFFFFFFFF),
      )
      ..drawCircle(at, dotRadius, Paint()..color = dotColor);
  }

  @override
  bool shouldRepaint(LocationPainter oldDelegate) =>
      oldDelegate.marker != marker ||
      oldDelegate.maxRangeKm != maxRangeKm ||
      oldDelegate.view != view;
}
