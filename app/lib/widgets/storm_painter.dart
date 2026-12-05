import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart';

import '../src/rust/api/storms.dart';
import '../src/storm_feed.dart';
import 'radar_geometry.dart';
import 'warning_painter.dart' show kWarningCasingColor, kWarningCasingWidth;

/// Storm colours, as `darxen_render::storms` draws them.
const kStormWhite = Color(0xFFFFFFFF);
const kStormPastGrey = Color(0xE6B8B8B8);
const kStormMesoYellow = Color(0xFFFFE03C);
const kStormTvsRed = Color(0xFFFF2D2D);

/// The hail marker's colour for `StormCellDto.hailLevel`; `null` for none.
Color? hailColor(String level) => switch (level) {
  'hail' => const Color(0xFF4CD964),
  'severe' => const Color(0xFFFFD60A),
  'large' => const Color(0xFFFF3B30),
  _ => null,
};

/// Storm IDs are labelled from this zoom (px per km) in.
const kStormLabelMinPxPerKm = 1.0;

/// Draws a [StormSceneDto] above the warnings: mesocyclone circles, cell
/// tracks and forecasts, cell markers with their IDs, hail triangles and
/// TVS triangles, each with a dark casing like the interstates'.
class StormPainter extends CustomPainter {
  StormPainter({
    required this.scene,
    required this.layers,
    required this.maxRangeKm,
    this.view,
  }) : super(repaint: view);

  final StormSceneDto scene;
  final StormLayers layers;
  final double maxRangeKm;
  final ValueListenable<Matrix4>? view;

  /// Cell markers drawn by the last paint (tests).
  @visibleForTesting
  int cellMarkers = 0;

  /// Forecast lines drawn by the last paint (tests).
  @visibleForTesting
  int forecastLines = 0;

  static Paint _stroke(Color color, double width) => Paint()
    ..color = color
    ..style = PaintingStyle.stroke
    ..strokeWidth = width
    ..strokeJoin = StrokeJoin.round
    ..strokeCap = StrokeCap.round
    ..isAntiAlias = true;

  /// Strokes [path] over its casing.
  static void _cased(Canvas canvas, ui.Path path, Color color, double width) {
    canvas.drawPath(
      path,
      _stroke(kWarningCasingColor, width + 2 * kWarningCasingWidth),
    );
    canvas.drawPath(path, _stroke(color, width));
  }

  /// Fills [path] over its casing.
  static void _filled(Canvas canvas, ui.Path path, Color color) {
    canvas.drawPath(
      path,
      _stroke(kWarningCasingColor, 2 * kWarningCasingWidth + 1),
    );
    canvas.drawPath(path, Paint()..color = color);
  }

  /// A triangle centred on [c], [r] px to each corner, pointing up (or down).
  static ui.Path _triangle(Offset c, double r, {bool down = false}) {
    final s = down ? -1.0 : 1.0;
    final dx = r * math.sqrt(3) / 2;
    return ui.Path()
      ..moveTo(c.dx, c.dy - s * r)
      ..lineTo(c.dx + dx, c.dy + s * r / 2)
      ..lineTo(c.dx - dx, c.dy + s * r / 2)
      ..close();
  }

  @override
  void paint(Canvas canvas, Size size) {
    cellMarkers = 0;
    forecastLines = 0;
    final geometry = RadarGeometry.fromView(
      size,
      maxRangeKm,
      view?.value ?? Matrix4.identity(),
    );
    Offset at(double x, double y) => geometry.kmToScreen(x, y);
    List<Offset> points(Float32List flat) => [
      for (var i = 0; i + 1 < flat.length; i += 2) at(flat[i], flat[i + 1]),
    ];
    ui.Path line(Offset from, List<Offset> to) {
      final path = ui.Path()..moveTo(from.dx, from.dy);
      for (final p in to) {
        path.lineTo(p.dx, p.dy);
      }
      return path;
    }

    canvas.save();
    canvas.clipRect(Offset.zero & size);

    if (layers.mesos) {
      for (final m in scene.mesos) {
        final c = at(m.xKm, m.yKm);
        final r = math.max(m.radiusKm * geometry.pxPerKm, 6.0);
        if (layers.tracks) {
          final past = points(m.past);
          final forecast = points(m.forecast);
          if (past.isNotEmpty)
            _cased(
              canvas,
              line(c, past),
              kStormMesoYellow.withValues(alpha: 0.45),
              1,
            );
          if (forecast.isNotEmpty)
            _cased(
              canvas,
              line(c, forecast),
              kStormMesoYellow.withValues(alpha: 0.6),
              1,
            );
        }
        _cased(
          canvas,
          ui.Path()..addOval(Rect.fromCircle(center: c, radius: r)),
          kStormMesoYellow,
          m.strong ? 3 : 1.5,
        );
      }
    }

    for (final cell in scene.cells) {
      final c = at(cell.xKm, cell.yKm);
      if (layers.tracks) {
        final past = points(cell.past);
        if (past.isNotEmpty) {
          _cased(canvas, line(c, past), kStormPastGrey, 1);
          for (final p in past) {
            canvas.drawCircle(p, 2.5, Paint()..color = kWarningCasingColor);
            canvas.drawCircle(p, 1.5, Paint()..color = kStormPastGrey);
          }
        }
        final forecast = points(cell.forecast);
        if (forecast.isNotEmpty) {
          forecastLines++;
          final path = line(c, forecast);
          var from = c;
          for (final (i, to) in forecast.indexed) {
            final d = to - from;
            final len = d.distance;
            if (len > 0) {
              final u = d / len;
              final n = Offset(-u.dy, u.dx);
              // A tick across each 15-minute point; an arrowhead at the end.
              path
                ..moveTo(to.dx + n.dx * 4, to.dy + n.dy * 4)
                ..lineTo(to.dx - n.dx * 4, to.dy - n.dy * 4);
              if (i == forecast.length - 1) {
                final base = to - u * 8;
                path
                  ..moveTo(base.dx + n.dx * 4.5, base.dy + n.dy * 4.5)
                  ..lineTo(to.dx, to.dy)
                  ..lineTo(base.dx - n.dx * 4.5, base.dy - n.dy * 4.5);
              }
            }
            from = to;
          }
          _cased(canvas, path, kStormWhite, 1.5);
        }
      }
      cellMarkers++;
      _cased(
        canvas,
        ui.Path()..addOval(Rect.fromCircle(center: c, radius: 3.5)),
        kStormWhite,
        1.5,
      );
      final hail = layers.hail ? hailColor(cell.hailLevel) : null;
      if (hail != null)
        _filled(canvas, _triangle(c.translate(0, -11), 5), hail);
      if (geometry.pxPerKm >= kStormLabelMinPxPerKm) {
        final label = TextPainter(
          text: TextSpan(
            text: cell.id,
            style: const TextStyle(
              color: kStormWhite,
              fontSize: 10.5,
              fontWeight: FontWeight.w600,
              shadows: [Shadow(color: Color(0xFF000000), blurRadius: 2)],
            ),
          ),
          textDirection: TextDirection.ltr,
        )..layout();
        label.paint(canvas, c.translate(6, -label.height - 2));
        label.dispose();
      }
    }

    if (layers.tvs) {
      for (final t in scene.tvs) {
        final path = _triangle(at(t.xKm, t.yKm), 7, down: true);
        if (t.elevated) {
          _cased(canvas, path, kStormTvsRed, 2);
        } else {
          _filled(canvas, path, kStormTvsRed);
        }
      }
    }
    canvas.restore();
  }

  @override
  bool shouldRepaint(StormPainter oldDelegate) =>
      !identical(oldDelegate.scene, scene) ||
      oldDelegate.layers != layers ||
      oldDelegate.maxRangeKm != maxRangeKm ||
      oldDelegate.view != view;
}
