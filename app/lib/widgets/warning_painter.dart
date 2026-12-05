import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';
import 'package:material_ui/material_ui.dart';

import '../src/clock.dart';
import '../src/warning_feed.dart';
import 'radar_geometry.dart';

/// The dark outline under every warning, as the interstates': its colour,
/// and its width on each side (`darxen_core::warnings::WARNING_CASING`).
const kWarningCasingColor = Color(0x99101418);
const kWarningCasingWidth = 1.0;

/// Strokes warning polygons over the radar: each ring gets a dark casing,
/// then its outline, over an optional faint fill. [shapes] come least
/// severe first, so tornado warnings end up on top.
class WarningPainter extends CustomPainter {
  WarningPainter({required this.shapes, required this.maxRangeKm, this.view})
    : super(repaint: view);

  final List<WarningShape> shapes;
  final double maxRangeKm;
  final ValueListenable<Matrix4>? view;

  @override
  void paint(Canvas canvas, Size size) {
    if (shapes.isEmpty) return;
    final geometry = RadarGeometry.fromView(
      size,
      maxRangeKm,
      view?.value ?? Matrix4.identity(),
    );
    final pxPerKm = geometry.pxPerKm;
    canvas.save();
    canvas.clipRect(Offset.zero & size);
    geometry.applyKmTransform(canvas);
    for (final shape in shapes) {
      final path = ringPath(shape.ringKm);
      if (path == null) continue;
      Paint stroke(Color color, double widthPx) => Paint()
        ..color = color
        ..style = PaintingStyle.stroke
        // The canvas scale also scales strokes; divide it back out.
        ..strokeWidth = widthPx / pxPerKm
        ..strokeJoin = StrokeJoin.round
        ..isAntiAlias = true;
      final color = Color(shape.color);
      if (shape.fillAlpha > 0) {
        canvas.drawPath(
          path,
          Paint()..color = color.withValues(alpha: shape.fillAlpha),
        );
      }
      canvas.drawPath(
        path,
        stroke(kWarningCasingColor, shape.widthPx + 2 * kWarningCasingWidth),
      );
      canvas.drawPath(path, stroke(color, shape.widthPx));
    }
    canvas.restore();
  }

  @override
  bool shouldRepaint(WarningPainter oldDelegate) =>
      !identical(oldDelegate.shapes, shapes) ||
      oldDelegate.maxRangeKm != maxRangeKm ||
      oldDelegate.view != view;
}

/// A closed path through `[x0, y0, x1, y1, …]`; `null` with fewer than three
/// points.
ui.Path? ringPath(List<double> ringKm) {
  if (ringKm.length < 6) return null;
  final path = ui.Path()..moveTo(ringKm[0], ringKm[1]);
  for (var i = 2; i + 1 < ringKm.length; i += 2) {
    path.lineTo(ringKm[i], ringKm[i + 1]);
  }
  return path..close();
}

/// The shapes whose polygon reaches into a [size] canvas under [geometry]
/// (by bounding box).
Iterable<WarningShape> shapesInView(
  List<WarningShape> shapes,
  RadarGeometry geometry,
  Size size,
) {
  final (x0, y1) = geometry.screenToKm(Offset.zero);
  final (x1, y0) = geometry.screenToKm(size.bottomRight(Offset.zero));
  return shapes.where((s) {
    final ring = s.ringKm;
    var (minX, minY, maxX, maxY) = (
      double.infinity,
      double.infinity,
      -double.infinity,
      -double.infinity,
    );
    for (var i = 0; i + 1 < ring.length; i += 2) {
      minX = math.min(minX, ring[i]);
      maxX = math.max(maxX, ring[i]);
      minY = math.min(minY, ring[i + 1]);
      maxY = math.max(maxY, ring[i + 1]);
    }
    return maxX >= x0 && minX <= x1 && maxY >= y0 && minY <= y1;
  });
}

/// `expires in 23 min`, `expires in 1 h 5 min`, or `expired 4 min ago`.
String expiresIn(int expiresEpoch, int nowEpoch) {
  final minutes = ((expiresEpoch - nowEpoch) / 60).round();
  String span(int m) => m >= 60 ? '${m ~/ 60} h ${m % 60} min' : '$m min';
  return minutes >= 0
      ? 'expires in ${span(minutes)}'
      : 'expired ${span(-minutes)} ago';
}

/// A warning's headline, event, office, expiry, motion and tags, and the
/// full text, selectable.
class WarningDetailsSheet extends StatelessWidget {
  const WarningDetailsSheet({super.key, required this.detail});

  final WarningDetail detail;

  @override
  Widget build(BuildContext context) {
    final now = clock.now().millisecondsSinceEpoch ~/ 1000;
    final office = detail.senderName ?? detail.office;
    final facts = [
      '${detail.event} · $office',
      expiresIn(detail.expiresEpoch.toInt(), now),
      ?detail.motion,
      ...detail.tags,
      if (detail.source == 'IEM') 'Source: Iowa Environmental Mesonet',
    ];
    final text = [
      detail.description,
      ?detail.instruction,
    ].where((t) => t.isNotEmpty).join('\n\n');
    final theme = Theme.of(context);
    return SafeArea(
      child: Padding(
        key: const Key('warningDetails'),
        padding: const EdgeInsets.fromLTRB(16, 12, 16, 16),
        child: SingleChildScrollView(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            mainAxisSize: MainAxisSize.min,
            children: [
              Text(
                detail.headline ?? detail.event,
                style: theme.textTheme.titleMedium,
              ),
              const SizedBox(height: 8),
              for (final fact in facts)
                Text(fact, style: theme.textTheme.bodyMedium),
              if (text.isNotEmpty) ...[
                const SizedBox(height: 12),
                SelectableText(
                  text,
                  style: theme.textTheme.bodySmall?.copyWith(
                    fontFamily: 'NotoSansMono',
                  ),
                ),
              ],
              const SizedBox(height: 8),
              SelectableText(detail.vtec, style: theme.textTheme.labelSmall),
            ],
          ),
        ),
      ),
    );
  }
}

/// Opens [WarningDetailsSheet] (when there is a navigator: not on the car
/// display).
Future<void> showWarningDetails(
  BuildContext context,
  WarningDetail detail,
) async {
  if (Navigator.maybeOf(context) == null) return;
  await showModalBottomSheet<void>(
    context: context,
    isScrollControlled: true,
    useSafeArea: true,
    backgroundColor: const Color(0xFF181C20),
    constraints: BoxConstraints(
      maxHeight: MediaQuery.sizeOf(context).height * 0.8,
      maxWidth: 640,
    ),
    builder: (context) => Theme(
      data: ThemeData.dark(),
      child: WarningDetailsSheet(detail: detail),
    ),
  );
}
