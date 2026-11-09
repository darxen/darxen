import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';

import '../src/rust/api/overlay.dart';
import 'radar_geometry.dart';

/// A bundled `.shp` asset and how to stroke it.
@immutable
class OverlayStyle {
  const OverlayStyle({
    required this.asset,
    required this.color,
    this.strokeWidth = 1.0,
  });

  /// Asset key of the `.shp` file, e.g. `assets/shapefiles/states.shp`.
  final String asset;
  final Color color;

  /// Stroke width in logical pixels, independent of zoom.
  final double strokeWidth;

  @override
  bool operator ==(Object other) =>
      other is OverlayStyle &&
      other.asset == asset &&
      other.color == color &&
      other.strokeWidth == strokeWidth;

  @override
  int get hashCode => Object.hash(asset, color, strokeWidth);
}

/// An overlay projected around one radar site.
class ProjectedOverlay {
  const ProjectedOverlay(this.style, this.segments);

  final OverlayStyle style;

  /// `[x1, y1, x2, y2, …]` in km from the radar; x east, y north.
  final Float32List segments;

  /// Loads [style]'s asset and projects it in Rust around the given site.
  static Future<ProjectedOverlay> load(
    OverlayStyle style, {
    required double siteLat,
    required double siteLon,
    required double maxRangeKm,
    AssetBundle? bundle,
  }) async {
    final data = await (bundle ?? rootBundle).load(style.asset);
    final lines = await projectOverlay(
      shpBytes: data.buffer.asUint8List(data.offsetInBytes, data.lengthInBytes),
      siteLat: siteLat,
      siteLon: siteLon,
      maxRangeKm: maxRangeKm,
    );
    return ProjectedOverlay(style, lines.segments);
  }
}

/// Strokes km-space line segments over the radar.
///
/// The km → pixel transform comes from [RadarGeometry], the same mapping that
/// feeds the radar shader, and is applied to the canvas, so the segment
/// buffers go to the GPU untouched in one `drawRawPoints` call per layer.
/// Stroke widths are divided by the current scale, so lines keep a constant
/// on-screen width at every zoom.
class OverlayPainter extends CustomPainter {
  OverlayPainter({required this.overlays, required this.maxRangeKm, this.view})
      : super(repaint: view);

  final List<ProjectedOverlay> overlays;
  final double maxRangeKm;
  final ValueListenable<Matrix4>? view;

  @override
  void paint(Canvas canvas, Size size) {
    final geometry =
        RadarGeometry.fromView(size, maxRangeKm, view?.value ?? Matrix4.identity());
    final pxPerKm = geometry.pxPerKm;

    canvas.save();
    canvas.clipRect(Offset.zero & size);
    canvas.clipPath(
      Path()..addOval(Rect.fromCircle(center: geometry.origin, radius: geometry.rangeRadiusPx)),
    );
    geometry.applyKmTransform(canvas);

    for (final overlay in overlays) {
      final paint = Paint()
        ..color = overlay.style.color
        ..style = PaintingStyle.stroke
        // The canvas scale also scales strokes; divide it back out.
        ..strokeWidth = overlay.style.strokeWidth / pxPerKm
        ..strokeCap = StrokeCap.round
        ..isAntiAlias = true;
      canvas.drawRawPoints(ui.PointMode.lines, overlay.segments, paint);
    }
    canvas.restore();
  }

  @override
  bool shouldRepaint(OverlayPainter oldDelegate) =>
      !identical(oldDelegate.overlays, overlays) ||
      oldDelegate.maxRangeKm != maxRangeKm ||
      oldDelegate.view != view;
}
