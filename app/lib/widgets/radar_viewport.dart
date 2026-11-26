import 'dart:math' as math;

import 'package:flutter/gestures.dart';
import 'package:flutter/physics.dart';
import 'package:flutter/scheduler.dart';
import 'package:flutter/widgets.dart';

import '../src/rust/api/radar.dart';
import 'city_painter.dart';
import 'overlay_painter.dart';
import 'radar_geometry.dart';
import 'radar_view.dart';
import 'site_layer.dart';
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
///
/// **Radar sites**: [sites] are drawn above the map. Hovering one shows a
/// pointer and a tooltip; with a [SitePickerScope] above, clicking one
/// selects it and `S` hides the layer. When the shown radar changes, the
/// view first holds the new radar where it was on screen, then glides it to
/// the centre ([recenterDuration]).
class RadarViewport extends StatefulWidget {
  const RadarViewport({
    super.key,
    required this.filePath,
    this.overlays = standardMapOverlays,
    this.cities = standardCities,
    this.sites = standardSites,
    this.siteLookup = const FfiSiteLookup(),
    this.controller,
    this.minScale,
    this.maxScale = 100.0,
    this.resetDuration = const Duration(milliseconds: 250),
    this.recenterDuration = const Duration(milliseconds: 300),
    this.onFrame,
    this.sweeps,
    this.showSweep = true,
  });

  final String filePath;

  /// `false` draws the map without the radar (see [RadarView.showSweep]).
  final bool showSweep;

  /// Preloaded sweeps to draw from (see [RadarView.sweeps]).
  final SweepCache<RadarSweepResource>? sweeps;

  /// Called with each newly decoded frame once it is on screen (see
  /// [RadarView.onFrame]).
  final ValueChanged<RadarFrame>? onFrame;

  /// Line layers above the radar, bottom to top.
  final List<OverlayStyle> overlays;

  /// City layer drawn above every line layer; `null` hides cities.
  final CityStyle? cities;

  /// Radar sites drawn above cities; `null` hides them.
  final SiteStyle? sites;

  /// The site table and projections (the bridge; a fake in tests).
  final SiteLookup siteLookup;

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

  /// How long the view takes to bring a newly selected radar to the centre.
  final Duration recenterDuration;

  @override
  State<RadarViewport> createState() => RadarViewportState();
}

/// A uniform-scale + translation view matrix (z scaled too, as
/// `InteractiveViewer` does).
Matrix4 viewMatrix(double scale, Offset translation) => Matrix4.identity()
  ..setEntry(0, 0, scale)
  ..setEntry(1, 1, scale)
  ..setEntry(2, 2, scale)
  ..setEntry(0, 3, translation.dx)
  ..setEntry(1, 3, translation.dy);

/// The two views of a switch to another radar on a canvas of [size]:
///
/// * `jump`: the new radar's frame drawn where that radar sat on screen in
///   the old view ([newSiteKm]: the new radar in the old projection), at the
///   same km scale, so the switch itself does not move the map;
/// * `centred`: the same scale with the new radar at the canvas centre.
({Matrix4 jump, Matrix4 centred}) recenterViews({
  required Size size,
  required Matrix4 oldView,
  required double oldMaxRangeKm,
  required double newMaxRangeKm,
  required (double, double) newSiteKm,
}) {
  final old = RadarGeometry.fromView(size, oldMaxRangeKm, oldView);
  final at = old.kmToScreen(newSiteKm.$1, newSiteKm.$2);
  final scale = old.pxPerKm / (size.shortestSide / 2 / newMaxRangeKm);
  final centre = size.center(Offset.zero);
  return (
    jump: viewMatrix(scale, at - centre * scale),
    centred: viewMatrix(scale, centre - centre * scale),
  );
}

/// Friction coefficient for pan flings, the same one `InteractiveViewer` uses.
const double _kFlingDrag = 0.0000135;

/// Mouse-wheel scroll delta that zooms by a factor of e (as `InteractiveViewer`).
const double _kWheelScaleFactor = 200.0;

class RadarViewportState extends State<RadarViewport> with TickerProviderStateMixin {
  /// The range zoom 1 fits to the shorter side: the first frame's, then
  /// fixed. Every layer maps km to pixels with it, so a product or site
  /// with another range (velocity's 300 km after reflectivity's 460, a
  /// TDWR) keeps the scale and nothing moves when it arrives.
  double? _viewRangeKm;

  /// [_viewRangeKm], or 460 km until the first frame arrives.
  double get _maxRangeKm => _viewRangeKm ?? 460;

  /// The shown frame's own range, for the double-tap reset.
  double? _frameRangeKm;

  /// The shown frame's radar, once a frame is on screen.
  (double, double)? _site;

  double get _minScale => widget.minScale ?? RadarViewport.minScaleForRange(_maxRangeKm);

  void _onFrame(RadarFrame frame) {
    final oldSite = _site;
    // The first frame sets the scale; RadarView drew it with its own range
    // until now, which is the same.
    if (_viewRangeKm == null) setState(() => _viewRangeKm = frame.maxRangeKm);
    _frameRangeKm = frame.maxRangeKm;
    _site = (frame.siteLat, frame.siteLon);
    if (oldSite != null &&
        ((oldSite.$1 - frame.siteLat).abs() > SiteMapResource.siteToleranceDeg ||
            (oldSite.$2 - frame.siteLon).abs() > SiteMapResource.siteToleranceDeg)) {
      _recenter(oldSite, frame);
      // The sites move with the new radar. Another frame from the same
      // radar (a playing loop) keeps the hover and its tooltip.
      _setHover(null, null);
    }
    widget.onFrame?.call(frame);
  }

  /// Holds the new radar where it was on screen, then glides it to the centre.
  void _recenter((double, double) oldSite, RadarFrame frame) {
    final size = context.size;
    if (size == null || size.isEmpty) return;
    final (double, double) newSiteKm;
    try {
      newSiteKm = widget.siteLookup.projectPoint(oldSite.$1, oldSite.$2, frame.siteLat, frame.siteLon);
    } catch (_) {
      return; // no projection: the view simply stays where it is
    }
    final views = recenterViews(
      size: size,
      oldView: _controller.value,
      // One scale for every frame: the zoom carries over unchanged.
      oldMaxRangeKm: _maxRangeKm,
      newMaxRangeKm: _maxRangeKm,
      newSiteKm: newSiteKm,
    );
    _stopMotion();
    _controller.value = views.jump;
    animateTo(views.centred, duration: widget.recenterDuration);
  }

  // -- Radar sites ------------------------------------------------------------

  final _sites = SiteInteraction();

  /// Mouse position and the hovered site's tooltip lines.
  Offset? _hoverPoint;
  List<String>? _tooltip;

  bool _sitesShownWith(SitePicker? picker) => widget.sites != null && (picker?.sitesVisible ?? true);

  /// The site under viewport-local [point], if the site layer is drawn.
  int? _siteAt(Offset point) {
    final site = _site;
    final size = context.size;
    final shown = _sitesShownWith(SitePickerScope.read(context));
    if (site == null || size == null || !shown || _sites.layer == null) return null;
    final geometry = RadarGeometry.fromView(size, _maxRangeKm, _controller.value);
    return siteAt(
      point,
      geometry: geometry,
      siteLat: site.$1,
      siteLon: site.$2,
      placements: _sites.placements,
      lookup: widget.siteLookup,
    );
  }

  void _setHover(int? index, Offset? point) {
    final layer = _sites.layer;
    List<String>? tooltip;
    final site = _site;
    final size = context.size;
    if (index != null && point != null && layer != null && site != null && size != null) {
      final (x, y) = RadarGeometry.fromView(size, _maxRangeKm, _controller.value).screenToKm(point);
      final at = widget.siteLookup.unproject(site.$1, site.$2, x, y);
      tooltip = [siteDescription(layer.sites[index]), formatLatLon(at.latDeg, at.lonDeg)];
    }
    _sites.hovered = index;
    if (tooltip == null && _tooltip == null) return;
    setState(() {
      _hoverPoint = point;
      _tooltip = tooltip;
    });
  }

  void _onHover(PointerHoverEvent event) {
    final index = _siteAt(event.localPosition);
    _setHover(index, index == null ? null : event.localPosition);
  }

  void _onTapUp(TapUpDetails details) {
    final picker = SitePickerScope.read(context);
    final index = _siteAt(details.localPosition);
    final layer = _sites.layer;
    if (picker == null || index == null || layer == null) return;
    final icao = layer.sites[index].icao;
    // Tapping the radar already selected does nothing.
    if (icao == picker.selectedSite) return;
    picker.selectSite(icao);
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
    _sites.dispose();
    super.dispose();
  }

  // -- View math ------------------------------------------------------------

  void _setView(double scale, Offset translation) {
    // z is scaled too, matching InteractiveViewer, so consumers can read the
    // zoom with Matrix4.getMaxScaleOnAxis() (which includes the z axis).
    _controller.value = viewMatrix(scale, translation);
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

  /// Fits the shown frame's range to the view, centred on the radar.
  void _resetView() {
    final size = context.size;
    final frameRange = _frameRangeKm;
    if (size == null || frameRange == null) return animateTo(Matrix4.identity());
    final scale = _maxRangeKm / frameRange;
    final centre = size.center(Offset.zero);
    animateTo(viewMatrix(scale, centre - centre * scale));
  }

  /// Animates the view to [target] (a uniform scale + translation) over
  /// [duration] (default [RadarViewport.resetDuration]). New input stops it.
  void animateTo(Matrix4 target, {Duration? duration}) {
    _stopMotion();
    _resetAnimation.duration = duration ?? widget.resetDuration;
    _resetTween = Matrix4Tween(begin: _controller.value.clone(), end: target)
        .chain(CurveTween(curve: Curves.easeOutCubic))
        .animate(_resetAnimation);
    _resetAnimation.forward(from: 0);
  }

  @override
  Widget build(BuildContext context) {
    final picker = SitePickerScope.maybeOf(context);
    final sitesShown = _sitesShownWith(picker);
    final tooltip = _tooltip;
    final hoverPoint = _hoverPoint;
    // Opaque hit testing: gestures register anywhere in the viewport, even
    // where (or before) the radar has painted nothing.
    final viewport = Listener(
      behavior: HitTestBehavior.opaque,
      onPointerSignal: _onPointerSignal,
      child: MouseRegion(
        cursor: tooltip != null ? SystemMouseCursors.click : MouseCursor.defer,
        onHover: sitesShown ? _onHover : null,
        onExit: (_) => _setHover(null, null),
        child: GestureDetector(
          behavior: HitTestBehavior.opaque,
          onScaleStart: _onScaleStart,
          onScaleUpdate: _onScaleUpdate,
          onScaleEnd: _onScaleEnd,
          onDoubleTap: _resetView,
          // Only with a picker to tell: a tap handler delays single taps
          // by the double-tap timeout.
          onTapUp: picker != null && sitesShown ? _onTapUp : null,
          // Pan/zoom repaints stay inside the radar's own layer.
          child: RepaintBoundary(
            child: RadarView(
              widget.filePath,
              overlays: widget.overlays,
              cities: widget.cities,
              sites: widget.sites,
              showSites: sitesShown,
              siteInteraction: _sites,
              siteLookup: widget.siteLookup,
              view: _controller,
              viewRangeKm: _viewRangeKm,
              onFrame: _onFrame,
              sweeps: widget.sweeps,
              showSweep: widget.showSweep,
            ),
          ),
        ),
      ),
    );
    // Always the same Stack, with the tooltip as an optional second child:
    // wrapping the viewport only while hovering would remount the RadarView
    // beneath and reload its map.
    return Stack(
      fit: StackFit.expand,
      alignment: Alignment.topLeft,
      children: [
        viewport,
        if (tooltip != null && hoverPoint != null)
          Positioned(
            left: hoverPoint.dx + 14,
            top: hoverPoint.dy + 16,
            child: IgnorePointer(child: SiteTooltip(lines: tooltip)),
          ),
      ],
    );
  }
}

/// The hovered site's name and the position under the cursor.
class SiteTooltip extends StatelessWidget {
  const SiteTooltip({super.key, required this.lines});

  final List<String> lines;

  @override
  Widget build(BuildContext context) {
    return DecoratedBox(
      key: const Key('siteTooltip'),
      decoration: BoxDecoration(
        color: const Color(0xE6101418),
        border: Border.all(color: const Color(0x6600D8FF)),
        borderRadius: BorderRadius.circular(4),
      ),
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 5),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.start,
          // The viewport works without a Directionality ancestor.
          textDirection: TextDirection.ltr,
          children: [
            for (final (i, line) in lines.indexed)
              Text(
                line,
                textDirection: TextDirection.ltr,
                style: TextStyle(
                  color: i == 0 ? const Color(0xFFF2F2F2) : const Color(0xFFB0B8C0),
                  fontSize: i == 0 ? 12.5 : 11.5,
                  fontWeight: i == 0 ? FontWeight.w600 : FontWeight.normal,
                ),
              ),
          ],
        ),
      ),
    );
  }
}
