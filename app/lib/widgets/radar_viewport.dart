import 'dart:math' as math;

import 'package:flutter/gestures.dart';
import 'package:flutter/physics.dart';
import 'package:flutter/scheduler.dart';
import 'package:flutter/widgets.dart';

import '../src/rust/api/radar.dart';
import 'city_painter.dart';
import 'overlay_painter.dart';
import 'radar_view.dart';
import 'sweep_cache.dart';

/// The standard map stack, drawn bottom to top above the radar:
/// rivers → highways → counties (dashed) → states. Cities go on top
/// ([standardCities]). Assets come from `tools/prepare-map-assets.sh`.
///
/// Zoomed out, the finer layers drop away ([OverlayStyle.minPxPerKm]): a
/// whole-CONUS view draws only states (and the largest cities).
const standardMapOverlays = <OverlayStyle>[
  OverlayStyle(
    asset: 'assets/shapefiles/rivers.shp',
    color: Color(0xB34A90E2),
    strokeWidth: 1.0,
    minPxPerKm: 0.5,
  ),
  OverlayStyle(
    asset: 'assets/shapefiles/highways.shp',
    color: Color(0x80A8A8A8),
    strokeWidth: 1.0,
    minPxPerKm: 0.4,
  ),
  OverlayStyle(
    asset: 'assets/shapefiles/counties.shp',
    color: Color(0x99B3B3B3),
    strokeWidth: 0.75,
    dash: DashPattern(4, 3),
    // A 40 km county is ~14 px across here: about two dash periods.
    minPxPerKm: 0.35,
  ),
  OverlayStyle(
    asset: 'assets/shapefiles/states.shp',
    color: Color(0xE6FFFFFF),
    strokeWidth: 1.5,
  ),
];

/// City markers and labels, the top layer of the standard map stack.
const standardCities = CityStyle(
  shpAsset: 'assets/shapefiles/cities.shp',
  dbfAsset: 'assets/shapefiles/cities.dbf',
);

/// Pan / pinch-zoom / wheel-zoom / double-tap-reset viewport around a [RadarView].
///
/// The gestures write a uniform-scale + translation matrix into a
/// [TransformationController]; the viewport never transforms the radar
/// itself. The radar shader and the overlay painter both read that matrix and
/// redraw at screen resolution, so radials stay sharp, map lines keep a
/// constant pixel width, and the two layers share one km → screen mapping.
///
/// Gesture handling is implemented here rather than with `InteractiveViewer`
/// because its pan fling keeps forcing absolute translations after a
/// mouse-wheel zoom, so zooming during a fling did not stay anchored at the
/// cursor. Here, any new input first stops a running fling or reset.
class RadarViewport extends StatefulWidget {
  const RadarViewport({
    super.key,
    required this.filePath,
    this.overlays = standardMapOverlays,
    this.cities = standardCities,
    this.controller,
    this.minScale,
    this.maxScale = 100.0,
    this.resetDuration = const Duration(milliseconds: 250),
    this.onFrame,
    this.sweeps,
  });

  final String filePath;

  /// Preloaded sweeps to draw from (see [RadarView.sweeps]).
  final SweepCache<RadarSweepResource>? sweeps;

  /// Called with each newly decoded frame once it is on screen (see
  /// [RadarView.onFrame]).
  final ValueChanged<RadarFrame>? onFrame;

  /// Line layers above the radar, bottom to top.
  final List<OverlayStyle> overlays;

  /// City layer drawn above every line layer; `null` hides cities.
  final CityStyle? cities;

  /// Optional external controller (e.g. to read or set the view in tests).
  final TransformationController? controller;
  /// Smallest zoom; `null` (the default) zooms out until [minViewKm] spans
  /// the shorter side, from the frame's range ([minScaleForRange]).
  final double? minScale;

  /// Distance across the shorter side when fully zoomed out by default.
  static const minViewKm = 6000.0;

  /// The zoom at which [minViewKm] spans the shorter side, for a frame whose
  /// range ([maxRangeKm]) spans it at zoom 1: about 0.15 for 460 km.
  static double minScaleForRange(double maxRangeKm) => maxRangeKm * 2 / minViewKm;
  final double maxScale;
  final Duration resetDuration;

  @override
  State<RadarViewport> createState() => _RadarViewportState();
}

/// Friction coefficient for pan flings, the same one `InteractiveViewer` uses.
const double _kFlingDrag = 0.0000135;

/// Mouse-wheel scroll delta that zooms by a factor of e (as `InteractiveViewer`).
const double _kWheelScaleFactor = 200.0;

class _RadarViewportState extends State<RadarViewport> with TickerProviderStateMixin {
  /// The shown frame's range; 460 km until the first frame arrives.
  double _maxRangeKm = 460;

  double get _minScale => widget.minScale ?? RadarViewport.minScaleForRange(_maxRangeKm);

  void _onFrame(RadarFrame frame) {
    _maxRangeKm = frame.maxRangeKm;
    widget.onFrame?.call(frame);
  }

  TransformationController? _ownController;
  late final AnimationController _resetAnimation;
  Animation<Matrix4>? _resetTween;
  late final Ticker _flingTicker;
  FrictionSimulation? _flingX;
  FrictionSimulation? _flingY;

  // Per-gesture state.
  double _gestureStartScale = 1.0;
  Offset _gestureSceneFocal = Offset.zero;
  bool _gestureScaled = false;

  TransformationController get _controller =>
      widget.controller ?? (_ownController ??= TransformationController());

  double get _scale => _controller.value.entry(0, 0);
  Offset get _translation => Offset(_controller.value.entry(0, 3), _controller.value.entry(1, 3));

  @override
  void initState() {
    super.initState();
    _resetAnimation = AnimationController(vsync: this, duration: widget.resetDuration)
      ..addListener(_onResetTick);
    _flingTicker = createTicker(_onFlingTick);
  }

  @override
  void didUpdateWidget(RadarViewport oldWidget) {
    super.didUpdateWidget(oldWidget);
    _resetAnimation.duration = widget.resetDuration;
    if (oldWidget.controller != widget.controller) {
      // A fling or reset in flight targets the old controller's view.
      _stopMotion();
      _resetTween = null;
      if (widget.controller != null) {
        _ownController?.dispose();
        _ownController = null;
      }
    }
  }

  @override
  void dispose() {
    _flingTicker.dispose();
    _resetAnimation.dispose();
    _ownController?.dispose();
    super.dispose();
  }

  // -- View math ------------------------------------------------------------

  void _setView(double scale, Offset translation) {
    // z is scaled too, matching InteractiveViewer, so consumers can read the
    // zoom with Matrix4.getMaxScaleOnAxis() (which includes the z axis).
    _controller.value = Matrix4.identity()
      ..setEntry(0, 0, scale)
      ..setEntry(1, 1, scale)
      ..setEntry(2, 2, scale)
      ..setEntry(0, 3, translation.dx)
      ..setEntry(1, 3, translation.dy);
  }

  /// Screen (viewport-local) point → unzoomed canvas ("scene") point.
  Offset _toScene(Offset screen) => (screen - _translation) / _scale;

  /// Sets the scale (clamped) so that [sceneFocal] lands on [screenFocal].
  void _zoomAbout(double scale, Offset sceneFocal, Offset screenFocal) {
    final clamped = scale.clamp(_minScale, widget.maxScale);
    _setView(clamped, screenFocal - sceneFocal * clamped);
  }

  /// Multiplies the scale by [factor], keeping the scene point under [screenPoint] fixed.
  void _zoomBy(double factor, Offset screenPoint) {
    _stopMotion();
    _zoomAbout(_scale * factor, _toScene(screenPoint), screenPoint);
  }

  /// Every new input wins over an in-flight fling or reset animation.
  void _stopMotion() {
    if (_flingTicker.isActive) _flingTicker.stop();
    if (_resetAnimation.isAnimating) _resetAnimation.stop();
  }

  // -- Drag / pinch / trackpad pan-zoom ---------------------------------------

  void _onScaleStart(ScaleStartDetails details) {
    _stopMotion();
    _gestureStartScale = _scale;
    _gestureSceneFocal = _toScene(details.localFocalPoint);
    _gestureScaled = false;
  }

  void _onScaleUpdate(ScaleUpdateDetails details) {
    if (details.pointerCount > 1 || details.scale != 1.0) _gestureScaled = true;
    // Pan and pinch in one step: the scene point that was under the fingers at
    // the start stays under the (moving) focal point at the new scale.
    _zoomAbout(_gestureStartScale * details.scale, _gestureSceneFocal, details.localFocalPoint);
  }

  void _onScaleEnd(ScaleEndDetails details) {
    final velocity = details.velocity.pixelsPerSecond;
    if (_gestureScaled || velocity.distance < kMinFlingVelocity) return;
    final start = _translation;
    final tolerance = Tolerance(velocity: 10.0); // px/s: stop once imperceptible
    _flingX = FrictionSimulation(_kFlingDrag, start.dx, velocity.dx, tolerance: tolerance);
    _flingY = FrictionSimulation(_kFlingDrag, start.dy, velocity.dy, tolerance: tolerance);
    _flingTicker.start();
  }

  void _onFlingTick(Duration elapsed) {
    final t = elapsed.inMicroseconds / Duration.microsecondsPerSecond;
    final x = _flingX!;
    final y = _flingY!;
    _setView(_scale, Offset(x.x(t), y.x(t)));
    if (x.isDone(t) && y.isDone(t)) _flingTicker.stop();
  }

  // -- Mouse wheel / trackpad scroll / platform pinch -------------------------

  void _onPointerSignal(PointerSignalEvent event) {
    if (event is PointerScrollEvent || event is PointerScaleEvent) {
      GestureBinding.instance.pointerSignalResolver.register(event, _handlePointerSignal);
    }
  }

  void _handlePointerSignal(PointerSignalEvent event) {
    switch (event) {
      case PointerScrollEvent(kind: PointerDeviceKind.trackpad):
        // Two-finger trackpad scroll pans, like a scrollable would.
        _stopMotion();
        _setView(_scale, _translation - event.scrollDelta);
      case PointerScrollEvent(:final scrollDelta) when scrollDelta.dy != 0:
        _zoomBy(math.exp(-scrollDelta.dy / _kWheelScaleFactor), event.localPosition);
      case PointerScaleEvent(:final scale):
        _zoomBy(scale, event.localPosition);
      default:
        break;
    }
  }

  // -- Double-tap reset -------------------------------------------------------

  void _onResetTick() {
    final tween = _resetTween;
    if (tween != null) _controller.value = tween.value;
  }

  void _resetView() {
    _stopMotion();
    _resetTween = Matrix4Tween(begin: _controller.value.clone(), end: Matrix4.identity())
        .chain(CurveTween(curve: Curves.easeOutCubic))
        .animate(_resetAnimation);
    _resetAnimation.forward(from: 0);
  }

  @override
  Widget build(BuildContext context) {
    // Opaque hit testing: gestures register anywhere in the viewport, even
    // where (or before) the radar has painted nothing.
    return Listener(
      behavior: HitTestBehavior.opaque,
      onPointerSignal: _onPointerSignal,
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onScaleStart: _onScaleStart,
        onScaleUpdate: _onScaleUpdate,
        onScaleEnd: _onScaleEnd,
        onDoubleTap: _resetView,
        // Pan/zoom repaints stay inside the radar's own layer.
        child: RepaintBoundary(
          child: RadarView(
            widget.filePath,
            overlays: widget.overlays,
            cities: widget.cities,
            view: _controller,
            onFrame: _onFrame,
            sweeps: widget.sweeps,
          ),
        ),
      ),
    );
  }
}
