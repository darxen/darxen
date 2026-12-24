import 'dart:async';
import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';

import '../src/rust/api/volume.dart' show CrossSectionDto;
import '../src/storm3d_feed.dart';
import 'pan_zoom_detector.dart';
import 'radar_info_overlay.dart';
import 'radar_view.dart';

/// Drawn height over true height, to start with (the slider picks 1–10):
/// storms are about 15 km tall and hundreds wide, so at true scale they look
/// flat.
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

  static const minPitchDeg = 2.0;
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

  /// Where [p] (km) is on a canvas of [size], or `null` behind the camera.
  Offset? project((double, double, double) p, Size size) {
    final (ex, ey, ez) = eye;
    final v = (p.$1 - ex, p.$2 - ey, p.$3 - ez);
    double dot((double, double, double) a) =>
        a.$1 * v.$1 + a.$2 * v.$2 + a.$3 * v.$3;
    final depth = dot(forward);
    if (depth <= 1e-6) return null;
    final f = focal(size);
    return Offset(
      size.width / 2 + f * dot(right) / depth,
      size.height / 2 - f * dot(up) / depth,
    );
  }

  /// The point on the ground under [position] on a canvas of [size] (km
  /// east and north), or `null` at or above the horizon.
  (double, double)? groundAt(Offset position, Size size) {
    final f = focal(size);
    final s = position - Offset(size.width / 2, size.height / 2);
    final (fx, fy, fz) = forward;
    final (rx, ry, rz) = right;
    final (ux, uy, uz) = up;
    final d = (
      fx * f + rx * s.dx - ux * s.dy,
      fy * f + ry * s.dx - uy * s.dy,
      fz * f + rz * s.dx - uz * s.dy,
    );
    if (d.$3 >= -1e-9) return null;
    final (ex, ey, ez) = eye;
    final t = -ez / d.$3;
    return (ex + d.$1 * t, ey + d.$2 * t);
  }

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
  /// down tilts. The ground turns with the pointer, as if grabbed: dragging
  /// right swings the near side right.
  Storm3DCamera orbit(Offset delta) => copyWith(
    yawDeg: yawDeg + delta.dx * 0.3,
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
    this.smooth = false,
  });

  /// Owned by whoever captured it.
  final ui.Image image;

  /// The radar in [image], px.
  final Offset originPx;
  final double pxPerKm;

  /// Captured from a smoothed 2D view: sampled bilinearly, so zoomed in
  /// it stays smooth rather than showing the capture's pixels.
  final bool smooth;

  FilterQuality get filterQuality =>
      smooth ? FilterQuality.low : FilterQuality.none;
}

/// The storms in 3D, over [ground], from a camera the user orbits, tilts and
/// zooms: in [Storm3DMode.echoTops], [heights] (an echo tops frame) as
/// columns; in [Storm3DMode.reflectivity], [volume] (a Level II volume) as a
/// see-through cloud of reflectivity; in [Storm3DMode.surfaces], the same
/// volume as surfaces at each of [surfaces] (dBZ). A switch at the top picks
/// the mode ([onMode]), and chips below it the surfaces ([onSurface]).
///
/// With the volume, "Cross-section" takes two taps on the ground and shows
/// the vertical cut between them in a panel, the cut marked in 3D.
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
    this.mode = Storm3DMode.echoTops,
    this.volume,
    this.volumeStatus = Storm3DVolumeStatus.off,
    this.onMode,
    this.surfaces = storm3dSurfaceDbz,
    this.onSurface,
    this.exaggeration = storm3dExaggeration,
    this.onExaggeration,
    this.underInfo = false,
    this.background = const Color(0xFF101318),
    this.onCamera,
  });

  final Storm3DCamera initialCamera;

  /// The echo tops; `null` draws the ground alone.
  final RadarSweepResource? heights;

  /// What is drawn: [heights] or [volume].
  final Storm3DMode mode;

  /// The reflectivity volume; `null` draws the ground alone.
  final Storm3DVolume? volume;

  /// Where [volume] stands, for the note under the view.
  final Storm3DVolumeStatus volumeStatus;

  /// Called with the mode the switch picks; no switch without it.
  final ValueChanged<Storm3DMode>? onMode;

  /// The surface levels drawn, dBZ (of [storm3dSurfaceDbz]).
  final List<int> surfaces;

  /// Called with a surface level whose chip was tapped; no chips without it.
  final ValueChanged<int>? onSurface;

  /// How many times their true height storms are drawn.
  final double exaggeration;

  /// Called with the height the slider picks; no slider without it.
  final ValueChanged<double>? onExaggeration;

  /// The 2D view's info blocks are drawn over this view: its controls make
  /// room for them ([Storm3DInfoRoom]).
  final bool underInfo;
  final Storm3DGround? ground;

  /// The map's background, past the ground image.
  final Color background;

  /// Called whenever the camera moves (tests read it).
  final ValueChanged<Storm3DCamera>? onCamera;

  @override
  State<Storm3DView> createState() => Storm3DViewState();
}

class Storm3DViewState extends State<Storm3DView> {
  // The programs once loaded (kept, not their futures: a future answers in
  // the zone it was made in, gone in tests).
  static ui.FragmentProgram? _program;
  static ui.FragmentProgram? _volumeProgram;

  late final ValueNotifier<Storm3DCamera> _camera = ValueNotifier(
    widget.initialCamera,
  );
  ui.FragmentShader? _shader;
  ui.FragmentShader? _volumeShader;
  ui.Image? _blank;

  /// The camera now.
  Storm3DCamera get camera => _camera.value;

  // The cross-section: picking its two ends, then the cut between them.
  bool _picking = false;
  (double, double)? _sectionA;
  (double, double)? _sectionB;
  CrossSectionDto? _section;
  ui.Image? _sectionImage;
  // Cuts asked for, and the newest one shown: while an end is dragged each
  // move cuts again, and each upload that finishes shows if it's newer than
  // the one on screen, so the panel keeps up rather than waiting for the
  // drag to stop.
  int _sectionGeneration = 0;
  int _shownGeneration = 0;

  /// The end being dragged: 0 for A, 1 for B.
  int? _dragEnd;

  /// The cross-section's ends, km, once both are picked.
  ((double, double), (double, double))? get section {
    final (a, b) = (_sectionA, _sectionB);
    return a == null || b == null ? null : (a, b);
  }

  bool get _canSection =>
      widget.mode.usesVolume && widget.volume?.section != null;

  void _startSection() => setState(() {
    _picking = true;
    _clearSection();
  });

  void _clearSection() {
    _sectionA = null;
    _sectionB = null;
    _section = null;
    _dragEnd = null;
    _shownGeneration = ++_sectionGeneration;
    final image = _sectionImage;
    _sectionImage = null;
    if (image != null) {
      WidgetsBinding.instance.addPostFrameCallback((_) => image.dispose());
    }
  }

  void _onTapUp(TapUpDetails details, Size size) {
    if (!_picking) return;
    final g = _camera.value.groundAt(details.localPosition, size);
    if (g == null) return;
    setState(() {
      if (_sectionA == null) {
        _sectionA = g;
      } else {
        _sectionB = g;
        _picking = false;
        _cut();
      }
    });
  }

  /// Cuts the volume along the picked line, and uploads the cut.
  void _cut() {
    final cut = section;
    final sectioner = widget.volume?.section;
    if (cut == null || sectioner == null || !widget.mode.usesVolume) return;
    final ((ax, ay), (bx, by)) = cut;
    final dto = sectioner(ax, ay, bx, by);
    final generation = ++_sectionGeneration;
    _section = dto;
    unawaited(
      RadarSweepResource.imageFromRgba(dto.rgba, dto.width, dto.height).then((
        image,
      ) {
        if (!mounted || generation <= _shownGeneration) {
          image.dispose();
          return;
        }
        _shownGeneration = generation;
        final old = _sectionImage;
        setState(() => _sectionImage = image);
        if (old != null) {
          WidgetsBinding.instance.addPostFrameCallback((_) => old.dispose());
        }
      }),
    );
  }

  @override
  void didUpdateWidget(Storm3DView oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (!widget.mode.usesVolume || widget.volume == null) {
      if (_picking || _sectionA != null) {
        _picking = false;
        _clearSection();
      }
    } else if (!identical(oldWidget.volume, widget.volume) && section != null) {
      _cut(); // the same line through the new volume
    }
  }

  @override
  void initState() {
    super.initState();
    _camera.addListener(() => widget.onCamera?.call(_camera.value));
    // A right drag orbits: the browser's menu would open on it.
    if (kIsWeb) unawaited(BrowserContextMenu.disableContextMenu());
    unawaited(_init());
  }

  Future<void> _init() async {
    final program = _program ??= await ui.FragmentProgram.fromAsset(
      'shaders/storm3d.frag',
    );
    final volumeProgram = _volumeProgram ??= await ui.FragmentProgram.fromAsset(
      'shaders/storm3d_volume.frag',
    );
    final blank = await _blankImage();
    if (!mounted) {
      blank.dispose();
      return;
    }
    setState(() {
      _shader = program.fragmentShader();
      _volumeShader = volumeProgram.fragmentShader();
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
    _volumeShader?.dispose();
    _blank?.dispose();
    _sectionImage?.dispose();
    if (kIsWeb) unawaited(BrowserContextMenu.enableContextMenu());
    super.dispose();
  }

  // Gestures. A secondary-button or Ctrl drag orbits; one pointer pans; two
  // pinch, twist and tilt.
  bool _orbiting = false;
  double _lastScale = 1;
  double _lastRotation = 0;

  /// Where the latest pointer went down: a drag starts only after its
  /// slop, by when it may have left the end it was grabbing.
  Offset? _downAt;

  void _onPointerDown(PointerDownEvent event) {
    _downAt = event.localPosition;
    _orbiting =
        event.kind == PointerDeviceKind.mouse &&
        (event.buttons & kSecondaryMouseButton != 0 ||
            HardwareKeyboard.instance.isControlPressed);
  }

  /// How near an end a drag must start to move it, px.
  static const _grabPx = 28.0;

  void _onScaleStart(ScaleStartDetails details, Size size) {
    _lastScale = 1;
    _lastRotation = 0;
    _dragEnd = null;
    final cut = section;
    if (cut == null || details.pointerCount != 1 || _orbiting) return;
    final camera = _camera.value;
    var nearest = _grabPx;
    for (final (i, end) in [cut.$1, cut.$2].indexed) {
      final at = camera.project((end.$1, end.$2, 0), size);
      final d = at == null
          ? double.infinity
          : (at - (_downAt ?? details.localFocalPoint)).distance;
      if (d < nearest) {
        nearest = d;
        _dragEnd = i;
      }
    }
  }

  void _onScaleUpdate(ScaleUpdateDetails details, Size size) {
    final end = _dragEnd;
    if (end != null) {
      final g = _camera.value.groundAt(details.localFocalPoint, size);
      if (g != null) {
        setState(() {
          if (end == 0) {
            _sectionA = g;
          } else {
            _sectionB = g;
          }
          _cut();
        });
      }
      return;
    }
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

  /// The first end alone, while the second is being picked.
  ((double, double), (double, double))? get _pickedA {
    final a = _sectionA;
    return a == null || _sectionB != null ? null : (a, a);
  }

  /// The note under the view, when there's something to say.
  String? get _note {
    if (widget.mode == Storm3DMode.echoTops) {
      return widget.heights == null ? 'No echo tops yet' : null;
    }
    if (_picking) {
      return _sectionA == null
          ? 'Tap where the cross-section starts'
          : 'Tap where it ends';
    }
    final volume = widget.volume;
    if (volume != null) {
      final t = DateTime.fromMillisecondsSinceEpoch(
        volume.scanEpoch * 1000,
        isUtc: true,
      );
      String two(int v) => v.toString().padLeft(2, '0');
      return 'Volume scan ${two(t.hour)}:${two(t.minute)}Z';
    }
    return switch (widget.volumeStatus) {
      Storm3DVolumeStatus.none => 'No volume scan in the last day',
      Storm3DVolumeStatus.failed => "The volume scan didn't load",
      _ => 'Loading the newest volume scan',
    };
  }

  @override
  Widget build(BuildContext context) {
    final shader = _shader;
    final volumeShader = _volumeShader;
    final blank = _blank;
    final reflectivity = widget.mode.usesVolume;
    return LayoutBuilder(
      builder: (context, constraints) {
        final size = constraints.biggest;
        final canvas = Listener(
          behavior: HitTestBehavior.opaque,
          onPointerDown: _onPointerDown,
          onPointerSignal: _onPointerSignal,
          child: GestureDetector(
            behavior: HitTestBehavior.opaque,
            // While picking the cross-section's ends, taps pick (with no
            // wait for a second tap); otherwise a double tap resets.
            onDoubleTap: _picking
                ? null
                : () => _camera.value = widget.initialCamera,
            onTapUp: _picking ? (d) => _onTapUp(d, size) : null,
            // Swallow the context menu's right click.
            onSecondaryTapUp: (_) {},
            child: PanZoomDetector(
              onStart: (d) => _onScaleStart(d, size),
              onUpdate: (d) => _onScaleUpdate(d, size),
              onEnd: (_) => _dragEnd = null,
              child: CustomPaint(
                key: const Key('storm3dCanvas'),
                size: Size.infinite,
                painter: shader == null || volumeShader == null || blank == null
                    ? null
                    : reflectivity
                    ? Storm3DVolumePainter(
                        shader: volumeShader,
                        blank: blank,
                        camera: _camera,
                        volume: widget.volume,
                        surfaces: widget.mode == Storm3DMode.surfaces
                            ? widget.surfaces
                            : null,
                        section: section ?? _pickedA,
                        exaggeration: widget.exaggeration,
                        ground: widget.ground,
                        background: widget.background,
                        devicePixelRatio: MediaQuery.devicePixelRatioOf(
                          context,
                        ),
                      )
                    : Storm3DPainter(
                        shader: shader,
                        blank: blank,
                        camera: _camera,
                        heights: widget.heights,
                        exaggeration: widget.exaggeration,
                        ground: widget.ground,
                        background: widget.background,
                      ),
              ),
            ),
          ),
        );
        final room = widget.underInfo
            ? Storm3DInfoRoom.of(context, size)
            : Storm3DInfoRoom.none;
        final note = _note;
        final onMode = widget.onMode;
        final onSurface = widget.onSurface;
        final cut = _section;
        final ends = section ?? _pickedA;
        return Stack(
          fit: StackFit.expand,
          children: [
            canvas,
            if (ends != null)
              ValueListenableBuilder<Storm3DCamera>(
                valueListenable: _camera,
                builder: (context, camera, _) => _SectionEnds(
                  a: camera.project((ends.$1.$1, ends.$1.$2, 0), size),
                  b: section == null
                      ? null
                      : camera.project((ends.$2.$1, ends.$2.$2, 0), size),
                ),
              ),
            Align(
              alignment: Alignment.topCenter,
              child: Padding(
                padding: room.controls,
                // Smaller on a view too narrow for the switch.
                child: FittedBox(
                  fit: BoxFit.scaleDown,
                  alignment: Alignment.topCenter,
                  child: Column(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      if (onMode != null)
                        _ModeSwitch(mode: widget.mode, onMode: onMode),
                      if (onSurface != null &&
                          widget.mode == Storm3DMode.surfaces)
                        Padding(
                          padding: const EdgeInsets.only(top: 6),
                          child: _SurfaceChips(
                            on: widget.surfaces,
                            onSurface: onSurface,
                          ),
                        ),
                      if (_canSection)
                        Padding(
                          padding: const EdgeInsets.only(top: 6),
                          child: _Pill(
                            key: const Key('storm3dSection'),
                            label: 'Cross-section',
                            on: _picking || section != null,
                            onTap: _picking || section != null
                                ? () => setState(() {
                                    _picking = false;
                                    _clearSection();
                                  })
                                : _startSection,
                          ),
                        ),
                      if (widget.onExaggeration case final onHeight?)
                        Padding(
                          padding: const EdgeInsets.only(top: 6),
                          child: _HeightSlider(
                            value: widget.exaggeration,
                            onChanged: onHeight,
                          ),
                        ),
                    ],
                  ),
                ),
              ),
            ),
            if (note != null || cut != null)
              Align(
                alignment: Alignment.bottomCenter,
                child: Padding(
                  padding: EdgeInsets.only(
                    bottom: cut != null || room.narrow ? room.bottom : 0,
                  ),
                  child: Column(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      if (note != null)
                        IgnorePointer(
                          child: Padding(
                            padding: const EdgeInsets.only(bottom: 12),
                            child: Text(
                              note,
                              key: Key(
                                widget.heights == null && !reflectivity
                                    ? 'storm3dNoHeights'
                                    : 'storm3dNote',
                              ),
                              style: const TextStyle(
                                color: Color(0xB3FFFFFF),
                                fontSize: 13,
                                decoration: TextDecoration.none,
                              ),
                            ),
                          ),
                        ),
                      if (cut != null)
                        _CrossSectionPanel(
                          key: const Key('storm3dSectionPanel'),
                          section: cut,
                          image: _sectionImage,
                          onClose: () => setState(_clearSection),
                        ),
                    ],
                  ),
                ),
              ),
          ],
        );
      },
    );
  }
}

/// Where the 3D view's own controls go around the 2D view's info blocks,
/// which are drawn over it: the site and legend top left, the times top
/// right, the product and status along the bottom. Sized from the blocks'
/// own metrics, so it follows the text size.
///
/// A wide view has room between the top blocks for the controls. A narrow
/// portrait one (a phone) doesn't: the controls go below the times and
/// right of the legend, and the scan note above the bottom blocks. The
/// cross-section panel always sits above the bottom blocks.
@immutable
class Storm3DInfoRoom {
  const Storm3DInfoRoom({
    required this.narrow,
    required this.controls,
    required this.bottom,
  });

  /// No blocks to make room for.
  static const none = Storm3DInfoRoom(
    narrow: false,
    controls: EdgeInsets.fromLTRB(8, 8, 8, 0),
    bottom: 0,
  );

  /// Narrower than this (and taller than wide), the controls don't fit
  /// between the top blocks.
  static const narrowBelow = 600.0;

  /// The widest legend: a bar, a tick and four characters (`+200`).
  static const legendWidth =
      2 * kInfoPadding + kLegendBarWidth + kLegendLabelGap + 4 * 8.0;

  factory Storm3DInfoRoom.of(BuildContext context, Size size) {
    final insets = InfoInsets.of(context);
    final scaler =
        MediaQuery.maybeTextScalerOf(context) ?? TextScaler.noScaling;
    double block(int lines) =>
        2 * kInfoPadding +
        lines * scaler.scale(kInfoFontSize) * kInfoLineHeight;
    final narrow = size.width < narrowBelow && size.height > size.width;
    // The status block: the frame position over the next update.
    final bottom = insets.bottom + 2 * kInfoMargin + block(2);
    return Storm3DInfoRoom(
      narrow: narrow,
      controls: narrow
          ? EdgeInsets.fromLTRB(
              insets.left + 2 * kInfoMargin + legendWidth,
              // Below the times (scan, product, date).
              insets.top + 2 * kInfoMargin + block(3),
              insets.right + kInfoMargin,
              0,
            )
          : EdgeInsets.fromLTRB(8, insets.top + 8, 8, 0),
      bottom: bottom,
    );
  }

  final bool narrow;

  /// Padding for the top controls.
  final EdgeInsets controls;

  /// Room the bottom blocks take, from the view's bottom edge.
  final double bottom;
}

/// The two modes, side by side: the shown one lit.
class _ModeSwitch extends StatelessWidget {
  const _ModeSwitch({required this.mode, required this.onMode});

  final Storm3DMode mode;
  final ValueChanged<Storm3DMode> onMode;

  @override
  Widget build(BuildContext context) {
    Widget option(Storm3DMode m, String label) => _Pill(
      key: Key('storm3dMode.${m.name}'),
      label: label,
      on: m == mode,
      onTap: m == mode ? null : () => onMode(m),
    );

    return _PillRow(
      children: [
        option(Storm3DMode.echoTops, 'Echo tops'),
        option(Storm3DMode.reflectivity, 'Reflectivity'),
        option(Storm3DMode.surfaces, 'Surfaces'),
      ],
    );
  }
}

/// The surfaces' levels, each switched on and off.
class _SurfaceChips extends StatelessWidget {
  const _SurfaceChips({required this.on, required this.onSurface});

  final List<int> on;
  final ValueChanged<int> onSurface;

  @override
  Widget build(BuildContext context) => _PillRow(
    children: [
      for (final dbz in storm3dSurfaceDbz)
        _Pill(
          key: Key('storm3dSurface.$dbz'),
          label: '$dbz dBZ',
          on: on.contains(dbz),
          onTap: () => onSurface(dbz),
        ),
    ],
  );
}

/// Pills on one dark, rounded strip.
class _PillRow extends StatelessWidget {
  const _PillRow({required this.children});

  final List<Widget> children;

  @override
  Widget build(BuildContext context) => Container(
    padding: const EdgeInsets.all(2),
    decoration: BoxDecoration(
      color: const Color(0xB3101318),
      borderRadius: BorderRadius.circular(16),
    ),
    child: Row(mainAxisSize: MainAxisSize.min, children: children),
  );
}

/// A rounded label, lit when [on].
class _Pill extends StatelessWidget {
  const _Pill({
    super.key,
    required this.label,
    required this.on,
    required this.onTap,
  });

  final String label;
  final bool on;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) => GestureDetector(
    behavior: HitTestBehavior.opaque,
    onTap: onTap,
    child: Container(
      padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 6),
      decoration: BoxDecoration(
        color: on ? const Color(0xFF3B7DD8) : const Color(0x00000000),
        borderRadius: BorderRadius.circular(14),
      ),
      child: Text(
        label,
        style: TextStyle(
          color: on ? const Color(0xFFFFFFFF) : const Color(0xCCFFFFFF),
          fontSize: 13,
          decoration: TextDecoration.none,
        ),
      ),
    ),
  );
}

/// The drawn height of storms, 1 to 10 times true, in half steps.
class _HeightSlider extends StatelessWidget {
  const _HeightSlider({required this.value, required this.onChanged});

  final double value;
  final ValueChanged<double> onChanged;

  static const min = 1.0, max = 10.0, _track = 140.0;

  void _at(double dx) {
    final f = (dx / _track).clamp(0.0, 1.0);
    final v = ((min + f * (max - min)) * 2).round() / 2;
    if (v != value) onChanged(v);
  }

  @override
  Widget build(BuildContext context) {
    final f = ((value - min) / (max - min)).clamp(0.0, 1.0);
    String label(double v) =>
        'Height ×${v.toStringAsFixed(v % 1 == 0 ? 0 : 1)}';
    const style = TextStyle(
      color: Color(0xCCFFFFFF),
      fontSize: 13,
      decoration: TextDecoration.none,
    );
    return Container(
      padding: const EdgeInsets.fromLTRB(12, 4, 12, 4),
      decoration: BoxDecoration(
        color: const Color(0xB3101318),
        borderRadius: BorderRadius.circular(16),
      ),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          // As wide as the widest value, so the track stays put.
          Stack(
            children: [
              Opacity(opacity: 0, child: Text(label(9.5), style: style)),
              Text(
                label(value),
                key: const Key('storm3dHeightLabel'),
                style: style,
              ),
            ],
          ),
          const SizedBox(width: 10),
          GestureDetector(
            key: const Key('storm3dHeight'),
            behavior: HitTestBehavior.opaque,
            onTapDown: (d) => _at(d.localPosition.dx),
            onHorizontalDragUpdate: (d) => _at(d.localPosition.dx),
            child: SizedBox(
              width: _track,
              height: 24,
              child: CustomPaint(painter: _SliderPainter(f)),
            ),
          ),
        ],
      ),
    );
  }
}

class _SliderPainter extends CustomPainter {
  _SliderPainter(this.f);

  final double f;

  @override
  void paint(Canvas canvas, Size size) {
    final y = size.height / 2;
    final x = f * size.width;
    canvas
      ..drawLine(
        Offset(0, y),
        Offset(size.width, y),
        Paint()
          ..color = const Color(0x55FFFFFF)
          ..strokeWidth = 3
          ..strokeCap = StrokeCap.round,
      )
      ..drawLine(
        Offset(0, y),
        Offset(x, y),
        Paint()
          ..color = const Color(0xFF3B7DD8)
          ..strokeWidth = 3
          ..strokeCap = StrokeCap.round,
      )
      ..drawCircle(Offset(x, y), 7, Paint()..color = const Color(0xFFFFFFFF));
  }

  @override
  bool shouldRepaint(_SliderPainter old) => old.f != f;
}

/// "A" and "B" at the cross-section's ends on screen.
class _SectionEnds extends StatelessWidget {
  const _SectionEnds({required this.a, required this.b});

  final Offset? a;
  final Offset? b;

  @override
  Widget build(BuildContext context) {
    // A ring to grab at each end, and its letter.
    Widget handle(Offset p) => Positioned(
      left: p.dx - 8,
      top: p.dy - 8,
      child: Container(
        width: 16,
        height: 16,
        decoration: BoxDecoration(
          shape: BoxShape.circle,
          border: Border.all(color: const Color(0xFFFFB840), width: 2),
        ),
      ),
    );
    Widget label(Offset p, String text) => Positioned(
      left: p.dx + 8,
      top: p.dy - 24,
      child: Text(
        text,
        style: const TextStyle(
          color: Color(0xFFFFB840),
          fontSize: 14,
          fontWeight: FontWeight.w700,
          decoration: TextDecoration.none,
          shadows: [Shadow(blurRadius: 3)],
        ),
      ),
    );
    final (a, b) = (this.a, this.b);
    return IgnorePointer(
      child: Stack(
        children: [
          if (a != null) ...[handle(a), label(a, 'A')],
          if (b != null) ...[handle(b), label(b, 'B')],
        ],
      ),
    );
  }
}

/// The cross-section from A to B: distance across, height up (kft, as the
/// echo tops), coloured by reflectivity.
class _CrossSectionPanel extends StatelessWidget {
  const _CrossSectionPanel({
    super.key,
    required this.section,
    required this.image,
    required this.onClose,
  });

  final CrossSectionDto section;
  final ui.Image? image;
  final VoidCallback onClose;

  @override
  Widget build(BuildContext context) {
    const text = TextStyle(
      color: Color(0xCCFFFFFF),
      fontSize: 12,
      decoration: TextDecoration.none,
    );
    final max = section.maxDbz;
    final title =
        'Cross-section A to B, ${section.lengthKm.round()} km'
        '${max == null ? ', no echo' : ', max ${max.round()} dBZ'}';
    return Container(
      margin: const EdgeInsets.fromLTRB(12, 0, 12, 12),
      padding: const EdgeInsets.fromLTRB(10, 6, 6, 8),
      constraints: const BoxConstraints(maxWidth: 760),
      decoration: BoxDecoration(
        color: const Color(0xE6101318),
        borderRadius: BorderRadius.circular(8),
      ),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            children: [
              Expanded(child: Text(title, style: text)),
              GestureDetector(
                key: const Key('storm3dSectionClose'),
                behavior: HitTestBehavior.opaque,
                onTap: onClose,
                child: const Padding(
                  padding: EdgeInsets.symmetric(horizontal: 8, vertical: 2),
                  child: Text('Close', style: text),
                ),
              ),
            ],
          ),
          const SizedBox(height: 4),
          SizedBox(
            height: 150,
            child: CustomPaint(
              painter: CrossSectionPainter(section: section, image: image),
            ),
          ),
        ],
      ),
    );
  }
}

/// Draws a [CrossSectionDto]: the cut stretched over the plot, with height
/// marks every 10 kft and distance marks along the bottom.
class CrossSectionPainter extends CustomPainter {
  CrossSectionPainter({required this.section, required this.image});

  final CrossSectionDto section;
  final ui.Image? image;

  static const _left = 34.0;
  static const _bottom = 16.0;

  @override
  void paint(Canvas canvas, Size size) {
    final plot = Rect.fromLTRB(_left, 0, size.width, size.height - _bottom);
    canvas.drawRect(plot, Paint()..color = const Color(0xFF1B2128));
    final image = this.image;
    if (image != null) {
      canvas.drawImageRect(
        image,
        Rect.fromLTWH(0, 0, image.width.toDouble(), image.height.toDouble()),
        plot,
        Paint()..filterQuality = FilterQuality.none,
      );
    }
    final line = Paint()
      ..color = const Color(0x40FFFFFF)
      ..strokeWidth = 1;
    final topKm = section.height * section.levelKm;
    void label(String text, Offset at, {bool right = false}) {
      final p = TextPainter(
        text: TextSpan(
          text: text,
          style: const TextStyle(color: Color(0xB3FFFFFF), fontSize: 10),
        ),
        textDirection: TextDirection.ltr,
      )..layout();
      p.paint(canvas, at - Offset(right ? p.width : p.width / 2, 0));
      p.dispose();
    }

    for (var kft = 0; kft * 0.3048 <= topKm; kft += 10) {
      final y = plot.bottom - kft * 0.3048 / topKm * plot.height;
      canvas.drawLine(Offset(plot.left, y), Offset(plot.right, y), line);
      label('$kft', Offset(_left - 4, y - 6), right: true);
    }
    label('kft', const Offset(_left - 4, 0), right: true);
    final length = section.lengthKm;
    if (length > 0) {
      final step = length > 200 ? 50 : (length > 80 ? 25 : 10);
      for (var km = 0; km <= length; km += step) {
        final x = plot.left + km / length * plot.width;
        canvas.drawLine(
          Offset(x, plot.bottom),
          Offset(x, plot.bottom + 3),
          line,
        );
        label('$km km', Offset(x, plot.bottom + 3));
      }
    }
  }

  @override
  bool shouldRepaint(CrossSectionPainter old) =>
      !identical(old.section, section) || !identical(old.image, image);
}

/// Sets the camera uniforms every 3D shader starts with, in their order;
/// returns the next index.
int _setCamera(ui.FragmentShader shader, Storm3DCamera c, Size size) {
  var i = 0;
  void set(double v) => shader.setFloat(i++, v);
  set(size.width);
  set(size.height);
  for (final v in [c.eye, c.forward, c.right, c.up]) {
    set(v.$1);
    set(v.$2);
    set(v.$3);
  }
  set(Storm3DCamera.focal(size));
  return i;
}

/// Sets the ground and background uniforms from [i]; returns the next.
int _setGround(
  ui.FragmentShader shader,
  int i,
  Storm3DGround? g,
  Color background,
) {
  void set(double v) => shader.setFloat(i++, v);
  set(g == null ? 0 : 1);
  set(g?.originPx.dx ?? 0);
  set(g?.originPx.dy ?? 0);
  set(g?.pxPerKm ?? 1);
  set((g?.image.width ?? 1).toDouble());
  set((g?.image.height ?? 1).toDouble());
  set(background.r);
  set(background.g);
  set(background.b);
  return i;
}

/// Paints `storm3d_volume.frag` over the whole canvas.
class Storm3DVolumePainter extends CustomPainter {
  Storm3DVolumePainter({
    required this.shader,
    required this.blank,
    required this.camera,
    required this.volume,
    this.surfaces,
    this.section,
    this.exaggeration = storm3dExaggeration,
    required this.ground,
    required this.background,
    this.devicePixelRatio = 1,
  }) : super(repaint: camera);

  final ui.FragmentShader shader;
  final ui.Image blank;
  final ValueListenable<Storm3DCamera> camera;
  final Storm3DVolume? volume;

  /// The screen's: above 1, the march runs once per logical pixel, not per
  /// device pixel, and is scaled up (see [paint]).
  final double devicePixelRatio;

  /// The surface levels, dBZ, lowest first; `null` draws the cloud.
  final List<int>? surfaces;

  /// The cross-section's ends, km, to mark.
  final ((double, double), (double, double))? section;

  /// How many times their true height echoes are drawn.
  final double exaggeration;
  final Storm3DGround? ground;
  final Color background;

  @override
  void paint(Canvas canvas, Size size) {
    final v = volume;
    final grid = v?.grid;
    var i = _setCamera(shader, camera.value, size);
    void set(double x) => shader.setFloat(i++, x);
    // In `storm3d_volume.frag`'s order.
    set(v == null ? 0 : 1);
    set((grid?.side ?? 1).toDouble());
    set((grid?.levels ?? 1).toDouble());
    set(grid?.cellKm ?? 1);
    set(grid?.levelKm ?? 1);
    set((grid?.atlasCols ?? 1).toDouble());
    set((grid?.atlasWidth ?? 1).toDouble());
    set((grid?.atlasHeight ?? 1).toDouble());
    set(exaggeration);
    set(v == null ? 0 : (v.echoTopKm + 1) * exaggeration);
    final levels = surfaces;
    set(levels == null ? 0 : 1);
    // Up to three levels, lowest first: codes (0 off), then opacities, the
    // innermost nearly opaque and the outer ones see-through.
    final on = levels ?? const [];
    for (var k = 0; k < 3; k++) {
      set(k < on.length ? on[k] * 2.0 + 66 : 0);
    }
    for (var k = 0; k < 3; k++) {
      set(
        k == on.length - 1
            ? 0.92
            : k == on.length - 2
            ? 0.5
            : 0.3,
      );
    }
    final cut = section;
    set(cut == null ? 0 : 1);
    set(cut?.$1.$1 ?? 0);
    set(cut?.$1.$2 ?? 0);
    set(cut?.$2.$1 ?? 0);
    set(cut?.$2.$2 ?? 0);
    _setGround(shader, i, ground, background);
    shader
      ..setImageSampler(0, v?.atlas ?? blank, filterQuality: FilterQuality.low)
      ..setImageSampler(1, v?.palette ?? blank)
      ..setImageSampler(
        2,
        ground?.image ?? blank,
        filterQuality: ground?.filterQuality ?? FilterQuality.none,
      );
    final paint = Paint()..shader = shader;
    if (devicePixelRatio <= 1 || size.isEmpty) {
      canvas.drawRect(Offset.zero & size, paint);
      return;
    }
    // Each pixel marches up to 224 steps, two texture reads each: at a
    // phone's 2.6× that's about 7× the pixels of one per logical pixel,
    // and the frame rate shows it. The cloud and surfaces are soft, so
    // drawn at logical resolution offscreen and scaled up they look all
    // but the same.
    final recorder = ui.PictureRecorder();
    Canvas(recorder).drawRect(Offset.zero & size, paint);
    final picture = recorder.endRecording();
    final image = picture.toImageSync(size.width.ceil(), size.height.ceil());
    picture.dispose();
    canvas.drawImageRect(
      image,
      Rect.fromLTWH(0, 0, image.width.toDouble(), image.height.toDouble()),
      Rect.fromLTWH(0, 0, image.width.toDouble(), image.height.toDouble()),
      Paint()..filterQuality = FilterQuality.low,
    );
    // The canvas holds its own reference until it's drawn.
    image.dispose();
  }

  @override
  bool shouldRepaint(Storm3DVolumePainter old) =>
      !identical(old.volume, volume) ||
      !listEquals(old.surfaces, surfaces) ||
      old.section != section ||
      old.exaggeration != exaggeration ||
      !identical(old.ground, ground) ||
      old.camera != camera ||
      old.background != background ||
      old.devicePixelRatio != devicePixelRatio ||
      !identical(old.shader, shader);
}

/// Paints `storm3d.frag` over the whole canvas.
class Storm3DPainter extends CustomPainter {
  Storm3DPainter({
    required this.shader,
    required this.blank,
    required this.camera,
    required this.heights,
    this.exaggeration = storm3dExaggeration,
    required this.ground,
    required this.background,
  }) : super(repaint: camera);

  /// How many times their true height columns are drawn.
  final double exaggeration;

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
    set(exaggeration);
    set(h == null ? 0 : maxKft * 0.3048 * exaggeration);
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
      ..setImageSampler(
        2,
        g?.image ?? blank,
        filterQuality: g?.filterQuality ?? FilterQuality.none,
      );
    canvas.drawRect(Offset.zero & size, Paint()..shader = shader);
  }

  @override
  bool shouldRepaint(Storm3DPainter old) =>
      !identical(old.heights, heights) ||
      old.exaggeration != exaggeration ||
      !identical(old.ground, ground) ||
      old.camera != camera ||
      old.background != background ||
      !identical(old.shader, shader);
}
