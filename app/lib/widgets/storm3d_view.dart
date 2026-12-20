import 'dart:async';
import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';

import 'radar_view.dart';

/// Drawn height of the echo tops over their true height: storms are about
/// 15 km tall and hundreds wide, so at true scale they look flat.
const storm3dExaggeration = 3.0;

/// The 3D view's vertical field of view.
const _fovDeg = 50.0;

/// A perspective camera orbiting a point on the ground: km, x east, y
/// north, z up, the radar at the origin.
@immutable
class Storm3DCamera {
  const Storm3DCamera({
    required this.targetKm,
    this.yawDeg = 0,
    this.pitchDeg = 55,
    required this.distanceKm,
  });

  /// The camera for a 2D view whose centre is at [centreKm] and whose
  /// shorter side spans [kmAcross]: looking north, 55° down, at the same
  /// point, from as far as shows about the same area.
  factory Storm3DCamera.fromMap({
    required (double, double) centreKm,
    required double kmAcross,
  }) => Storm3DCamera(
    targetKm: centreKm,
    distanceKm: (kmAcross / 2 / math.tan(_fovDeg / 2 * math.pi / 180)).clamp(
      minDistanceKm,
      maxDistanceKm,
    ),
  );

  static const minPitchDeg = 10.0;
  static const maxPitchDeg = 89.0;
  static const minDistanceKm = 5.0;
  static const maxDistanceKm = 1500.0;

  /// The point on the ground the camera looks at.
  final (double, double) targetKm;

  /// The compass heading the camera looks towards: 0 north, 90 east.
  final double yawDeg;

  /// How far below the horizon the camera looks.
  final double pitchDeg;

  /// From the camera to [targetKm].
  final double distanceKm;

  double get _yaw => yawDeg * math.pi / 180;
  double get _pitch => pitchDeg * math.pi / 180;

  /// The unit view direction.
  (double, double, double) get forward => (
    math.sin(_yaw) * math.cos(_pitch),
    math.cos(_yaw) * math.cos(_pitch),
    -math.sin(_pitch),
  );

  /// The unit screen-right direction (level).
  (double, double, double) get right => (math.cos(_yaw), -math.sin(_yaw), 0);

  /// The unit screen-up direction: right × forward.
  (double, double, double) get up {
    final (rx, ry, rz) = right;
    final (fx, fy, fz) = forward;
    return (ry * fz - rz * fy, rz * fx - rx * fz, rx * fy - ry * fx);
  }

  /// The camera's position.
  (double, double, double) get eye {
    final (fx, fy, fz) = forward;
    return (
      targetKm.$1 - fx * distanceKm,
      targetKm.$2 - fy * distanceKm,
      -fz * distanceKm,
    );
  }

  /// Pixels from the eye to the image plane on a canvas of [size].
  static double focal(Size size) =>
      size.height / 2 / math.tan(_fovDeg / 2 * math.pi / 180);

  Storm3DCamera copyWith({
    (double, double)? targetKm,
    double? yawDeg,
    double? pitchDeg,
    double? distanceKm,
  }) => Storm3DCamera(
    targetKm: targetKm ?? this.targetKm,
    yawDeg: (yawDeg ?? this.yawDeg) % 360,
    pitchDeg: (pitchDeg ?? this.pitchDeg).clamp(minPitchDeg, maxPitchDeg),
    distanceKm: (distanceKm ?? this.distanceKm).clamp(
      minDistanceKm,
      maxDistanceKm,
    ),
  );

  /// Moves the ground with a drag of [delta] px on a canvas of [size], so
  /// the point under the pointer stays under it (at the target's depth).
  Storm3DCamera pan(Offset delta, Size size) {
    final k = distanceKm / focal(size);
    final (rx, ry, _) = right;
    final (fx, fy) = (math.sin(_yaw), math.cos(_yaw));
    final along = delta.dy * k / math.max(math.sin(_pitch), 0.2);
    return copyWith(
      targetKm: (
        targetKm.$1 - rx * delta.dx * k + fx * along,
        targetKm.$2 - ry * delta.dx * k + fy * along,
      ),
    );
  }

  /// Turns and tilts around the target: [delta] px sideways turns, up and
  /// down tilts.
  Storm3DCamera orbit(Offset delta) => copyWith(
    yawDeg: yawDeg - delta.dx * 0.3,
    pitchDeg: pitchDeg + delta.dy * 0.25,
  );

  /// Closer by [factor] (> 1 zooms in).
  Storm3DCamera zoom(double factor) =>
      copyWith(distanceKm: distanceKm / factor);

  @override
  bool operator ==(Object other) =>
      other is Storm3DCamera &&
      other.targetKm == targetKm &&
      other.yawDeg == yawDeg &&
      other.pitchDeg == pitchDeg &&
      other.distanceKm == distanceKm;

  @override
  int get hashCode => Object.hash(targetKm, yawDeg, pitchDeg, distanceKm);

  @override
  String toString() =>
      'Storm3DCamera(target: $targetKm, yaw: $yawDeg, pitch: $pitchDeg, '
      'distance: $distanceKm)';
}

/// The 2D view captured top-down, and where the radar is in it.
@immutable
class Storm3DGround {
  const Storm3DGround({
    required this.image,
    required this.originPx,
    required this.pxPerKm,
  });

  /// Owned by whoever captured it.
  final ui.Image image;

  /// The radar in [image], px.
  final Offset originPx;
  final double pxPerKm;
}

/// The storms in 3D: [heights] (an echo tops frame) as columns standing on
/// [ground], from a camera the user orbits, tilts and zooms.
///
/// * one finger, or the mouse: drag pans;
/// * two fingers: pinch zooms, twist turns, moving both up or down tilts;
/// * the right mouse button, or Ctrl + drag: orbits;
/// * the wheel zooms; a double tap goes back to [initialCamera].
class Storm3DView extends StatefulWidget {
  const Storm3DView({
    super.key,
    required this.initialCamera,
    required this.heights,
    required this.ground,
    this.background = const Color(0xFF101318),
    this.onCamera,
  });

  final Storm3DCamera initialCamera;

  /// The echo tops; `null` draws the ground alone.
  final RadarSweepResource? heights;
  final Storm3DGround? ground;

  /// The map's background, past the ground image.
  final Color background;

  /// Called whenever the camera moves (tests read it).
  final ValueChanged<Storm3DCamera>? onCamera;

  @override
  State<Storm3DView> createState() => Storm3DViewState();
}

class Storm3DViewState extends State<Storm3DView> {
  static final Future<ui.FragmentProgram> _program =
      ui.FragmentProgram.fromAsset('shaders/storm3d.frag');

  late final ValueNotifier<Storm3DCamera> _camera = ValueNotifier(
    widget.initialCamera,
  );
  ui.FragmentShader? _shader;
  ui.Image? _blank;

  /// The camera now.
  Storm3DCamera get camera => _camera.value;

  @override
  void initState() {
    super.initState();
    _camera.addListener(() => widget.onCamera?.call(_camera.value));
    unawaited(_init());
  }

  Future<void> _init() async {
    final program = await _program;
    final blank = await _blankImage();
    if (!mounted) {
      blank.dispose();
      return;
    }
    setState(() {
      _shader = program.fragmentShader();
      _blank = blank;
    });
  }

  static Future<ui.Image> _blankImage() {
    final completer = Completer<ui.Image>();
    ui.decodeImageFromPixels(
      Uint8List(4),
      1,
      1,
      ui.PixelFormat.rgba8888,
      completer.complete,
    );
    return completer.future;
  }

  @override
  void dispose() {
    _camera.dispose();
    _shader?.dispose();
    _blank?.dispose();
    super.dispose();
  }

  // Gestures. A secondary-button or Ctrl drag orbits; one pointer pans; two
  // pinch, twist and tilt.
  bool _orbiting = false;
  double _lastScale = 1;
  double _lastRotation = 0;

  void _onPointerDown(PointerDownEvent event) {
    _orbiting =
        event.kind == PointerDeviceKind.mouse &&
        (event.buttons & kSecondaryMouseButton != 0 ||
            HardwareKeyboard.instance.isControlPressed);
  }

  void _onScaleStart(ScaleStartDetails details) {
    _lastScale = 1;
    _lastRotation = 0;
  }

  void _onScaleUpdate(ScaleUpdateDetails details, Size size) {
    var c = _camera.value;
    if (details.pointerCount >= 2) {
      c = c
          .zoom(details.scale / _lastScale)
          .copyWith(
            yawDeg:
                c.yawDeg - (details.rotation - _lastRotation) * 180 / math.pi,
          )
          .orbit(Offset(0, details.focalPointDelta.dy));
      _lastScale = details.scale;
      _lastRotation = details.rotation;
    } else if (_orbiting) {
      c = c.orbit(details.focalPointDelta);
    } else {
      c = c.pan(details.focalPointDelta, size);
    }
    _camera.value = c;
  }

  void _onPointerSignal(PointerSignalEvent event) {
    if (event is PointerScrollEvent) {
      _camera.value = _camera.value.zoom(math.exp(-event.scrollDelta.dy / 200));
    } else if (event is PointerScaleEvent) {
      _camera.value = _camera.value.zoom(event.scale);
    }
  }

  @override
  Widget build(BuildContext context) {
    final shader = _shader;
    final blank = _blank;
    return LayoutBuilder(
      builder: (context, constraints) {
        final size = constraints.biggest;
        final canvas = Listener(
          behavior: HitTestBehavior.opaque,
          onPointerDown: _onPointerDown,
          onPointerSignal: _onPointerSignal,
          child: GestureDetector(
            behavior: HitTestBehavior.opaque,
            onScaleStart: _onScaleStart,
            onScaleUpdate: (d) => _onScaleUpdate(d, size),
            onDoubleTap: () => _camera.value = widget.initialCamera,
            // Swallow the context menu's right click.
            onSecondaryTapUp: (_) {},
            child: CustomPaint(
              key: const Key('storm3dCanvas'),
              size: Size.infinite,
              painter: shader == null || blank == null
                  ? null
                  : Storm3DPainter(
                      shader: shader,
                      blank: blank,
                      camera: _camera,
                      heights: widget.heights,
                      ground: widget.ground,
                      background: widget.background,
                    ),
            ),
          ),
        );
        if (widget.heights != null) return canvas;
        return Stack(
          fit: StackFit.expand,
          children: [
            canvas,
            const Align(
              alignment: Alignment.bottomCenter,
              child: IgnorePointer(
                child: Padding(
                  padding: EdgeInsets.only(bottom: 12),
                  child: Text(
                    'No echo tops yet',
                    key: Key('storm3dNoHeights'),
                    style: TextStyle(color: Color(0xB3FFFFFF), fontSize: 13),
                  ),
                ),
              ),
            ),
          ],
        );
      },
    );
  }
}

/// Paints `storm3d.frag` over the whole canvas.
class Storm3DPainter extends CustomPainter {
  Storm3DPainter({
    required this.shader,
    required this.blank,
    required this.camera,
    required this.heights,
    required this.ground,
    required this.background,
  }) : super(repaint: camera);

  final ui.FragmentShader shader;

  /// A 1 × 1 transparent image for the samplers with nothing to show.
  final ui.Image blank;
  final ValueListenable<Storm3DCamera> camera;
  final RadarSweepResource? heights;
  final Storm3DGround? ground;
  final Color background;

  @override
  void paint(Canvas canvas, Size size) {
    final c = camera.value;
    final h = heights;
    final g = ground;
    var i = 0;
    void set(double v) => shader.setFloat(i++, v);
    void set3((double, double, double) v) {
      set(v.$1);
      set(v.$2);
      set(v.$3);
    }

    // In `storm3d.frag`'s order.
    set(size.width);
    set(size.height);
    set3(c.eye);
    set3(c.forward);
    set3(c.right);
    set3(c.up);
    set(Storm3DCamera.focal(size));
    final info = h?.frame.info;
    final maxKft = math.min((info?.maxEchoTopKft ?? 70) + 8, 70.0);
    set(h == null ? 0 : 1);
    set((h?.frame.numRadials ?? 1).toDouble());
    set((h?.frame.numBins ?? 1).toDouble());
    set(h?.frame.maxRangeKm ?? 1);
    // HW32 / HW33: the scale and offset (`ValueScale::EchoTops`).
    set(info?.scaleA ?? 1);
    set(info?.scaleB ?? 2);
    set(storm3dExaggeration);
    set(h == null ? 0 : maxKft * 0.3048 * storm3dExaggeration);
    set(g == null ? 0 : 1);
    set(g?.originPx.dx ?? 0);
    set(g?.originPx.dy ?? 0);
    set(g?.pxPerKm ?? 1);
    set((g?.image.width ?? 1).toDouble());
    set((g?.image.height ?? 1).toDouble());
    set(background.r);
    set(background.g);
    set(background.b);
    shader
      ..setImageSampler(0, h?.radialImage ?? blank)
      ..setImageSampler(1, h?.paletteImage ?? blank)
      ..setImageSampler(2, g?.image ?? blank);
    canvas.drawRect(Offset.zero & size, Paint()..shader = shader);
  }

  @override
  bool shouldRepaint(Storm3DPainter old) =>
      !identical(old.heights, heights) ||
      !identical(old.ground, ground) ||
      old.camera != camera ||
      old.background != background ||
      !identical(old.shader, shader);
}
