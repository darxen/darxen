import 'dart:async';
import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/gestures.dart';
import 'package:flutter/physics.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/scheduler.dart';
import 'package:flutter/widgets.dart';

import '../src/clock.dart';
import '../src/rust/api/overlay.dart' show CityPoint;
import '../src/rust/api/radar.dart';
import '../src/site_status.dart';
import '../src/storm3d_feed.dart';
import '../src/storm_feed.dart';
import '../src/warning_feed.dart';
import 'city_painter.dart';
import 'location_layer.dart';
import 'overlay_painter.dart';
import 'pan_zoom_detector.dart';
import 'radar_geometry.dart';
import 'radar_view.dart';
import 'site_layer.dart';
import 'storm3d_view.dart';
import 'storm_details.dart';
import 'sweep_cache.dart';
import 'warning_painter.dart';

/// The standard map stack, drawn bottom to top above the radar:
/// rivers → counties (dashed) → highways (muted yellow, cased) → states. Cities go on top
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
    asset: 'assets/shapefiles/counties.shp',
    color: Color(0x99B3B3B3),
    strokeWidth: 0.75,
    dash: DashPattern(4, 3),
    // A 40 km county is ~14 px across here: about two dash periods.
    minPxPerKm: 0.35,
  ),
  // Interstates (all of `highways.shp`): a muted yellow, apart from the grey
  // county dashes. Less saturated than the radar palettes' yellows and
  // oranges, and unlike a warning outline. Above counties, so a road along a
  // county line shows. The dark casing keeps them visible over 40–45 dBZ
  // yellows and anything else close to their colour.
  OverlayStyle(
    asset: 'assets/shapefiles/highways.shp',
    color: Color(0xE6D0B128),
    strokeWidth: 1.25,
    casing: Color(0x99101418),
    casingWidth: 1.0,
    minPxPerKm: 0.4,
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
    this.smooth = false,
    this.mapCenter,
    this.initialKmAcross,
    this.onWarningSummary,
  });

  /// Called with the warnings in effect at the shown frame within the view
  /// (`2 tornado · 3 severe`, see [warningSummary]) whenever that changes;
  /// `null` for none. Needs a [WarningScope] above.
  final ValueChanged<String?>? onWarningSummary;

  /// The Level III file to draw; `null` draws the map alone around
  /// [mapCenter] (the national map).
  final String? filePath;

  /// The map's centre (lat, lon) when there is no file.
  final (double, double)? mapCenter;

  /// Without a file: the initial zoom, as the km the canvas width spans.
  final double? initialKmAcross;

  /// `false` draws the map without the radar (see [RadarView.showSweep]).
  final bool showSweep;

  /// Draws the radar smoothed (see [RadarView.smooth]).
  final bool smooth;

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
  static double minScaleForRange(double maxRangeKm) =>
      maxRangeKm * 2 / minViewKm;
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
/// * `centred`: the same scale with the new radar at the canvas centre, or
///   with [fitRangeKm] filling the canvas's shorter side when given.
///
/// [oldSize] is the old view's canvas when it was another viewport (the
/// national map, before the loop bar took its share of the height).
({Matrix4 jump, Matrix4 centred}) recenterViews({
  required Size size,
  required Matrix4 oldView,
  required double oldMaxRangeKm,
  required double newMaxRangeKm,
  required (double, double) newSiteKm,
  Size? oldSize,
  double? fitRangeKm,
}) {
  final old = RadarGeometry.fromView(oldSize ?? size, oldMaxRangeKm, oldView);
  final at = old.kmToScreen(newSiteKm.$1, newSiteKm.$2);
  final scale = old.pxPerKm / (size.shortestSide / 2 / newMaxRangeKm);
  final fitted = fitRangeKm == null ? scale : newMaxRangeKm / fitRangeKm;
  final centre = size.center(Offset.zero);
  return (
    jump: viewMatrix(scale, at - centre * scale),
    centred: viewMatrix(fitted, centre - centre * fitted),
  );
}

/// [view] on a canvas resized from [oldSize] to [newSize] (a rotation, a
/// fold, a window resize, a banner taking some height): the km scale and the
/// map point at the centre stay; only the edges show more or less map.
Matrix4 resizedView({
  required Matrix4 view,
  required Size oldSize,
  required Size newSize,
  required double maxRangeKm,
}) {
  final old = RadarGeometry.fromView(oldSize, maxRangeKm, view);
  final (x, y) = old.screenToKm(oldSize.center(Offset.zero));
  final centre = newSize.center(Offset.zero);
  final scale = old.pxPerKm / (newSize.shortestSide / 2 / maxRangeKm);
  final origin = centre - Offset(x, -y) * old.pxPerKm;
  return viewMatrix(scale, origin - centre * scale);
}

/// A map view to carry into the next viewport: the national map's view
/// when a radar opens from it, so that the new viewport starts where the
/// map was and glides to the radar as a site switch does.
@immutable
class MapViewHandoff {
  const MapViewHandoff({
    required this.center,
    required this.view,
    required this.viewRangeKm,
    this.size,
    this.fit = false,
  });

  /// The old view's centre (lat, lon): where its "radar" was.
  final (double, double) center;
  final Matrix4 view;
  final double viewRangeKm;

  /// The old viewport's size, when known: the km scale is kept across a
  /// size change.
  final Size? size;

  /// The radar was picked from a list rather than found on the map: the
  /// glide also zooms until its first frame's range fills the view, as it
  /// would opening that radar directly.
  final bool fit;
}

/// Offers a [MapViewHandoff] to the first [RadarViewport] created below it.
class MapViewHandoffScope extends InheritedWidget {
  const MapViewHandoffScope({
    super.key,
    required this.handoff,
    required super.child,
  });

  final MapViewHandoff? handoff;

  @override
  bool updateShouldNotify(MapViewHandoffScope oldWidget) =>
      handoff != oldWidget.handoff;
}

/// Pans and zooms a [RadarViewport] from outside its own gestures: the car
/// display's touchpad, rotary knob and zoom buttons. Offsets and focal
/// points are logical pixels in the viewport.
class MapCommands {
  _MapCommandTarget? _target;

  /// Moves the map by [delta] (the content follows the finger).
  void panBy(Offset delta) => _target?.panBy(delta);

  /// Multiplies the zoom by [factor] about [focalPoint] (the viewport's
  /// centre when `null`).
  void zoomBy(double factor, {Offset? focalPoint}) =>
      _target?.zoomBy(factor, focalPoint);

  /// Whether a viewport is listening.
  bool get attached => _target != null;
}

abstract interface class _MapCommandTarget {
  void panBy(Offset delta);
  void zoomBy(double factor, Offset? focalPoint);
}

/// Hands [commands] to the [RadarViewport] below it.
class MapCommandScope extends InheritedWidget {
  const MapCommandScope({
    super.key,
    required this.commands,
    required super.child,
  });

  final MapCommands commands;

  @override
  bool updateShouldNotify(MapCommandScope oldWidget) =>
      commands != oldWidget.commands;
}

/// Friction coefficient for pan flings, the same one `InteractiveViewer` uses.
const double _kFlingDrag = 0.0000135;

/// Mouse-wheel scroll delta that zooms by a factor of e (as `InteractiveViewer`).
const double _kWheelScaleFactor = 200.0;

class RadarViewportState extends State<RadarViewport>
    with TickerProviderStateMixin
    implements _MapCommandTarget {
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

  double get _minScale =>
      widget.minScale ?? RadarViewport.minScaleForRange(_maxRangeKm);

  void _onFrame(RadarFrame frame) {
    final oldSite = _site;
    _frameEpoch = frame.info.volumeScanEpoch.toInt();
    // The first frame sets the scale; RadarView drew it with its own range
    // until now, which is the same.
    if (_viewRangeKm == null) setState(() => _viewRangeKm = frame.maxRangeKm);
    _frameRangeKm = frame.maxRangeKm;
    _site = (frame.siteLat, frame.siteLon);
    if (oldSite != null &&
        ((oldSite.$1 - frame.siteLat).abs() >
                SiteMapResource.siteToleranceDeg ||
            (oldSite.$2 - frame.siteLon).abs() >
                SiteMapResource.siteToleranceDeg)) {
      if (_in3D) {
        // The 3D view starts over at the new radar; leaving it shows the
        // whole radar.
        _saved2DView = Matrix4.identity();
        _camera3D = Storm3DCamera.fromMap(
          centreKm: (0, 0),
          kmAcross: 2 * _maxRangeKm,
        );
      } else {
        _recenter(oldSite, frame);
      }
      // The sites move with the new radar. Another frame from the same
      // radar (a playing loop) keeps the hover and its tooltip.
      _setHover(null, null);
    }
    widget.onFrame?.call(frame);
    _updateWarningSummary();
    if (_in3D) {
      // The new frame's echo tops, and its picture on the ground.
      setState(() {});
      _scheduleCapture();
    }
  }

  // -- 3D ---------------------------------------------------------------------

  Storm3DLayer? _storm3d;

  /// Whether the 3D view is on screen (see [_sync3D]).
  bool _in3D = false;

  /// The 2D view to go back to.
  Matrix4? _saved2DView;
  Storm3DCamera? _camera3D;
  Storm3DGround? _ground;
  final GlobalKey _groundKey = GlobalKey();
  final List<Timer> _captureTimers = [];
  int _captureGeneration = 0;

  // One capture at a time: frames that arrive during one (a loop playing
  // faster than captures finish) ask for one more after it, rather than
  // each starting its own and discarding the one before, which left the
  // ground behind for as long as the loop played.
  bool _capturing = false;
  bool _captureAgain = false;

  /// Shows or leaves the 3D view to match [Storm3DLayer.shown]. Entering
  /// keeps the 2D view to restore, shows the whole radar in 2D (the ground
  /// the 3D view stands on), and aims the camera at what the 2D view
  /// showed.
  void _sync3D() {
    final want =
        (_storm3d?.shown ?? false) &&
        widget.filePath != null &&
        widget.showSweep;
    if (want == _in3D) return;
    final size = _laidOutSize;
    if (want) {
      if (size == null) return;
      _stopMotion();
      final geometry = RadarGeometry.fromView(
        size,
        _maxRangeKm,
        _controller.value,
      );
      _camera3D = Storm3DCamera.fromMap(
        centreKm: geometry.screenToKm(size.center(Offset.zero)),
        kmAcross: size.shortestSide / geometry.pxPerKm,
      );
      _saved2DView = _controller.value.clone();
      _controller.value = Matrix4.identity();
      _in3D = true;
      _scheduleCapture();
    } else {
      _in3D = false;
      final saved = _saved2DView;
      if (saved != null) _controller.value = saved;
      _saved2DView = null;
      _camera3D = null;
      _dropGround();
    }
  }

  void _dropGround() {
    for (final t in _captureTimers) {
      t.cancel();
    }
    _captureTimers.clear();
    _captureGeneration++;
    _captureAgain = false;
    final old = _ground;
    _ground = null;
    // Painted this frame still: released after it.
    if (old != null) {
      SchedulerBinding.instance.addPostFrameCallback(
        (_) => old.image.dispose(),
      );
    }
  }

  /// Captures the ground after this frame, and again twice within 1.5 s:
  /// the map and warnings arrive after the frame.
  void _scheduleCapture() {
    for (final t in _captureTimers) {
      t.cancel();
    }
    _captureTimers
      ..clear()
      ..add(Timer(const Duration(milliseconds: 400), _captureAfterFrame))
      ..add(Timer(const Duration(milliseconds: 1500), _captureAfterFrame));
    _captureAfterFrame();
  }

  void _captureAfterFrame() {
    if (!mounted || !_in3D) return;
    SchedulerBinding.instance.addPostFrameCallback((_) => _capture());
    SchedulerBinding.instance.ensureVisualUpdate();
  }

  Future<void> _capture() async {
    final boundary = _groundKey.currentContext?.findRenderObject();
    final size = _laidOutSize;
    if (!mounted || !_in3D || size == null) return;
    if (boundary is! RenderRepaintBoundary || !boundary.hasSize) return;
    if (boundary.debugNeedsPaint) return _captureAfterFrame();
    if (_capturing) {
      _captureAgain = true;
      return;
    }
    final generation = _captureGeneration;
    final ratio = math.min(MediaQuery.devicePixelRatioOf(context), 2.0);
    final ui.Image image;
    _capturing = true;
    try {
      image = await boundary.toImage(pixelRatio: ratio);
    } catch (error) {
      debugPrint('3D ground: $error');
      return;
    } finally {
      _capturing = false;
      if (_captureAgain) {
        _captureAgain = false;
        _captureAfterFrame();
      }
    }
    if (!mounted || !_in3D || generation != _captureGeneration) {
      image.dispose();
      return;
    }
    final geometry = RadarGeometry.fromView(
      size,
      _maxRangeKm,
      Matrix4.identity(),
    );
    final old = _ground;
    setState(() {
      _ground = Storm3DGround(
        image: image,
        originPx: geometry.origin * ratio,
        pxPerKm: geometry.pxPerKm * ratio,
        smooth: widget.smooth,
      );
    });
    if (old != null) {
      SchedulerBinding.instance.addPostFrameCallback(
        (_) => old.image.dispose(),
      );
    }
  }

  // -- Warnings ---------------------------------------------------------------

  /// The shown frame's scan time.
  int? _frameEpoch;
  WarningLayer? _warnings;
  String? _warningSummary;

  // -- Storms -----------------------------------------------------------------

  StormLayer? _storms;

  /// The cities around the shown radar, for a storm's arrival.
  List<CityPoint> _cities = const [];

  /// The storm cell (or lone mesocyclone) under viewport-local [point].
  StormHit? _stormAt(Offset point) {
    final layer = _storms;
    final epoch = _frameEpoch;
    final size = context.size;
    if (layer == null || epoch == null || size == null || !widget.showSweep)
      return null;
    return layer.hitTest(
      epoch,
      RadarGeometry.fromView(size, _maxRangeKm, _controller.value),
      point,
    );
  }

  /// Reports the warnings within the view when they change.
  void _updateWarningSummary() {
    final report = widget.onWarningSummary;
    if (report == null) return;
    final layer = _warnings;
    final site = _site;
    final epoch = _frameEpoch;
    final size = _laidOutSize;
    String? summary;
    if (layer != null &&
        layer.visible &&
        site != null &&
        epoch != null &&
        size != null &&
        widget.showSweep) {
      final geometry = RadarGeometry.fromView(
        size,
        _maxRangeKm,
        _controller.value,
      );
      summary = warningSummary(
        shapesInView(layer.shapesAt(epoch, site.$1, site.$2), geometry, size),
      );
    }
    if (summary == _warningSummary) return;
    _warningSummary = summary;
    // Called from layout and dependency changes too: report after the frame.
    SchedulerBinding.instance.addPostFrameCallback((_) {
      if (mounted && _warningSummary == summary) report(summary);
    });
  }

  /// The warning under viewport-local [point], if the layer is shown.
  WarningDetail? _warningAt(Offset point) {
    final layer = _warnings;
    final site = _site;
    final epoch = _frameEpoch;
    final size = context.size;
    if (layer == null ||
        site == null ||
        epoch == null ||
        size == null ||
        !widget.showSweep)
      return null;
    final (x, y) = RadarGeometry.fromView(
      size,
      _maxRangeKm,
      _controller.value,
    ).screenToKm(point);
    return layer.hitTest(epoch, site.$1, site.$2, x, y);
  }

  /// Holds the new radar where it was on screen, then glides it to the centre.
  void _recenter((double, double) oldSite, RadarFrame frame) {
    final size = context.size;
    if (size == null || size.isEmpty) return;
    final (double, double) newSiteKm;
    try {
      newSiteKm = widget.siteLookup.projectPoint(
        oldSite.$1,
        oldSite.$2,
        frame.siteLat,
        frame.siteLon,
      );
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
      oldSize: _handoffSize,
      fitRangeKm: _fitHandoff ? frame.maxRangeKm : null,
    );
    _handoffSize = null;
    _fitHandoff = false;
    _stopMotion();
    _controller.value = views.jump;
    animateTo(views.centred, duration: widget.recenterDuration);
  }

  // -- Radar sites ------------------------------------------------------------

  final _sites = SiteInteraction();

  /// Mouse position and the hovered site's tooltip lines.
  Offset? _hoverPoint;
  List<String>? _tooltip;

  /// The hovered site, whose status lines join [_tooltip] when drawn.
  String? _tooltipSite;

  bool _sitesShownWith(SitePicker? picker) =>
      widget.sites != null && (picker?.sitesVisible ?? true);

  /// The site under viewport-local [point], if the site layer is drawn.
  int? _siteAt(Offset point) {
    final site = _site;
    final size = context.size;
    final shown = _sitesShownWith(SitePickerScope.read(context));
    if (site == null || size == null || !shown || _sites.layer == null)
      return null;
    final geometry = RadarGeometry.fromView(
      size,
      _maxRangeKm,
      _controller.value,
    );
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
    if (index != null &&
        point != null &&
        layer != null &&
        site != null &&
        size != null) {
      final (x, y) = RadarGeometry.fromView(
        size,
        _maxRangeKm,
        _controller.value,
      ).screenToKm(point);
      final at = widget.siteLookup.unproject(site.$1, site.$2, x, y);
      tooltip = [
        siteDescription(layer.sites[index]),
        formatLatLon(at.latDeg, at.lonDeg),
      ];
    }
    _sites.hovered = index;
    final icao = tooltip == null ? null : layer?.sites[index!].icao;
    if (icao != null && icao != _tooltipSite)
      SiteStatusScope.read(context)?.ensure(icao);
    if (tooltip == null && _tooltip == null) return;
    setState(() {
      _hoverPoint = point;
      _tooltip = tooltip;
      _tooltipSite = icao;
    });
  }

  void _onHover(PointerHoverEvent event) {
    final mine = _locationTooltip(event.localPosition);
    if (mine != null) {
      _sites.hovered = null;
      setState(() {
        _hoverPoint = event.localPosition;
        _tooltip = mine;
        _tooltipSite = null;
      });
      return;
    }
    final index = _siteAt(event.localPosition);
    _setHover(index, index == null ? null : event.localPosition);
  }

  void _onTapUp(TapUpDetails details) {
    final picker = SitePickerScope.read(context);
    final index = _siteAt(details.localPosition);
    final layer = _sites.layer;
    if (picker == null || index == null || layer == null) {
      // Not on a site: the storm there, else the warning, if any.
      final storm = _stormAt(details.localPosition);
      if (storm != null) {
        showStormDetails(
          context,
          storm,
          site: picker?.selectedSite ?? _storms?.site,
          cities: _cities,
        );
        return;
      }
      final warning = _warningAt(details.localPosition);
      if (warning != null) showWarningDetails(context, warning);
      return;
    }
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
  Offset get _translation =>
      Offset(_controller.value.entry(0, 3), _controller.value.entry(1, 3));

  @override
  void initState() {
    super.initState();
    _resetAnimation = AnimationController(
      vsync: this,
      duration: widget.resetDuration,
    )..addListener(_onResetTick);
    _flingTicker = createTicker(_onFlingTick);
    _site = widget.mapCenter;
    _controller.addListener(_updateWarningSummary);
    if (widget.filePath == null && widget.initialKmAcross != null) {
      SchedulerBinding.instance.addPostFrameCallback((_) {
        if (mounted) _controller.value = _homeView();
      });
    }
  }

  bool _handoffChecked = false;

  /// The handed-over view's canvas, until the first recenter uses it.
  Size? _handoffSize;

  /// The first recenter zooms to fit ([MapViewHandoff.fit]).
  bool _fitHandoff = false;
  LocationScope? _location;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    if (!_handoffChecked) {
      _handoffChecked = true;
      final handoff = context
          .getInheritedWidgetOfExactType<MapViewHandoffScope>()
          ?.handoff;
      // Start where the old map was: the first frame then glides from there.
      if (handoff != null && _site == null) {
        _site = handoff.center;
        _viewRangeKm = handoff.viewRangeKm;
        _controller.value = handoff.view.clone();
        _handoffSize = handoff.size;
        _fitHandoff = handoff.fit;
      }
    }
    final commands = context
        .getInheritedWidgetOfExactType<MapCommandScope>()
        ?.commands;
    if (!identical(commands, _commands)) {
      if (_commands?._target == this) _commands!._target = null;
      _commands = commands;
      commands?._target = this;
    }
    _warnings = WarningScope.maybeOf(context);
    _storms = StormScope.maybeOf(context);
    _storm3d = Storm3DScope.maybeOf(context);
    _sync3D();
    _updateWarningSummary();
    final location = LocationScope.maybeOf(context);
    if (!identical(location, _location)) {
      _location?.location.removeListener(_onLocation);
      _location?.recenter.removeListener(_centreLocation);
      _location = location;
      location?.location.addListener(_onLocation);
      location?.recenter.addListener(_centreLocation);
    }
  }

  void _onLocation() => setState(() {});

  MapCommands? _commands;

  @override
  void panBy(Offset delta) {
    // The 2D view is the 3D view's ground: it stays put.
    if (_in3D) return;
    _stopMotion();
    _setView(_scale, _translation + delta);
  }

  @override
  void zoomBy(double factor, Offset? focalPoint) {
    if (_in3D) return;
    final size = context.size;
    _zoomBy(
      factor,
      focalPoint ?? (size == null ? Offset.zero : size.center(Offset.zero)),
    );
  }

  /// The view a map without a file opens at: [RadarViewport.initialKmAcross]
  /// across the width, centred.
  Matrix4 _homeView() {
    final size = context.size;
    final across = widget.initialKmAcross;
    if (size == null || size.isEmpty || across == null)
      return Matrix4.identity();
    final basePxPerKm = size.shortestSide / 2 / _maxRangeKm;
    final scale = (size.width / across / basePxPerKm).clamp(
      _minScale,
      widget.maxScale,
    );
    final centre = size.center(Offset.zero);
    return viewMatrix(scale, centre - centre * scale);
  }

  /// The location marker around the map's centre, cached per site and fix.
  LocationMarker? _marker;
  Object? _markerKey;

  LocationMarker? _locationMarker() {
    final fix = _location?.location.value;
    final site = _site;
    if (fix == null || site == null) return null;
    final key = (site, fix);
    if (key == _markerKey) return _marker;
    _markerKey = key;
    try {
      final (x, y) = widget.siteLookup.projectPoint(
        site.$1,
        site.$2,
        fix.lat,
        fix.lon,
      );
      return _marker = LocationMarker(
        xKm: x,
        yKm: y,
        accuracyKm: fix.accuracyM / 1000,
      );
    } catch (_) {
      return _marker = null;
    }
  }

  /// Brings the location to the centre at the current zoom (`G`).
  void _centreLocation() {
    final marker = _locationMarker();
    final size = context.size;
    if (marker == null || size == null || size.isEmpty) return;
    final at = LocationPainter.dotAt(
      marker,
      size,
      _maxRangeKm,
      _controller.value,
    );
    final shift = size.center(Offset.zero) - at;
    animateTo(
      viewMatrix(_scale, _translation + shift),
      duration: widget.recenterDuration,
    );
  }

  /// The location tooltip's lines if [point] is on the dot.
  List<String>? _locationTooltip(Offset point) {
    final marker = _locationMarker();
    final fix = _location?.location.value;
    final size = context.size;
    if (marker == null || fix == null || size == null) return null;
    final at = LocationPainter.dotAt(
      marker,
      size,
      _maxRangeKm,
      _controller.value,
    );
    if ((point - at).distance >
        LocationPainter.dotRadius + LocationPainter.outline + 4)
      return null;
    final lookup = widget.siteLookup;
    // From the radar shown, or (the national map) the nearest one.
    final site = _site;
    final shown = widget.filePath == null || site == null
        ? null
        : lookup.nearest(site.$1, site.$2, 1);
    final index = shown ?? lookup.nearest(fix.lat, fix.lon, 20000);
    if (index == null) return const ['Your location'];
    final radar = lookup.sites[index];
    final km = _haversineKm(fix.lat, fix.lon, radar.latDeg, radar.lonDeg);
    return ['Your location · ${km.round()} km from ${radar.icao}'];
  }

  @override
  void didUpdateWidget(RadarViewport oldWidget) {
    super.didUpdateWidget(oldWidget);
    _resetAnimation.duration = widget.resetDuration;
    if (oldWidget.controller != widget.controller) {
      (oldWidget.controller ?? _ownController)?.removeListener(
        _updateWarningSummary,
      );
      // A fling or reset in flight targets the old controller's view.
      _stopMotion();
      _resetTween = null;
      if (widget.controller != null) {
        _ownController?.dispose();
        _ownController = null;
      }
      _controller.addListener(_updateWarningSummary);
    }
    _sync3D();
    // The ground is a picture of the 2D view: take it again smoothed, or
    // not.
    if (_in3D && widget.smooth != oldWidget.smooth) _scheduleCapture();
  }

  @override
  void dispose() {
    _controller.removeListener(_updateWarningSummary);
    if (_commands?._target == this) _commands!._target = null;
    _location?.location.removeListener(_onLocation);
    _location?.recenter.removeListener(_centreLocation);
    _flingTicker.dispose();
    _resetAnimation.dispose();
    _dropGround();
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
    _zoomAbout(
      _gestureStartScale * details.scale,
      _gestureSceneFocal,
      details.localFocalPoint,
    );
  }

  void _onScaleEnd(ScaleEndDetails details) {
    final velocity = details.velocity.pixelsPerSecond;
    if (_gestureScaled || velocity.distance < kMinFlingVelocity) return;
    final start = _translation;
    final tolerance = Tolerance(
      velocity: 10.0,
    ); // px/s: stop once imperceptible
    _flingX = FrictionSimulation(
      _kFlingDrag,
      start.dx,
      velocity.dx,
      tolerance: tolerance,
    );
    _flingY = FrictionSimulation(
      _kFlingDrag,
      start.dy,
      velocity.dy,
      tolerance: tolerance,
    );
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
      GestureBinding.instance.pointerSignalResolver.register(
        event,
        _handlePointerSignal,
      );
    }
  }

  void _handlePointerSignal(PointerSignalEvent event) {
    switch (event) {
      case PointerScrollEvent(kind: PointerDeviceKind.trackpad):
        // Two-finger trackpad scroll pans, like a scrollable would.
        _stopMotion();
        _setView(_scale, _translation - event.scrollDelta);
      case PointerScrollEvent(:final scrollDelta) when scrollDelta.dy != 0:
        _zoomBy(
          math.exp(-scrollDelta.dy / _kWheelScaleFactor),
          event.localPosition,
        );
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

  /// The running [animateTo]'s ends, to carry it across a resize.
  Matrix4? _resetBegin;
  Matrix4? _resetEnd;

  void _setResetTween(Matrix4 begin, Matrix4 end) {
    _resetBegin = begin;
    _resetEnd = end;
    _resetTween = Matrix4Tween(
      begin: begin,
      end: end,
    ).chain(CurveTween(curve: Curves.easeOutCubic)).animate(_resetAnimation);
  }

  /// The size the view was last laid out at.
  Size? _laidOutSize;

  /// Keeps the map's centre and scale when the viewport changes size
  /// ([resizedView]). Called during layout, before anything paints at the
  /// new size; only painters listen to the view.
  void _onLayout(Size size) {
    if (!size.isFinite || size.isEmpty) return;
    final old = _laidOutSize;
    _laidOutSize = size;
    if (old != size) _updateWarningSummary();
    if (old != size && _in3D) _scheduleCapture();
    // A handed-over view still waits for the first frame, which places it
    // by the old viewport's size ([recenterViews]).
    if (old == null || old == size || _handoffSize != null) return;
    Matrix4 resized(Matrix4 view) => resizedView(
      view: view,
      oldSize: old,
      newSize: size,
      maxRangeKm: _maxRangeKm,
    );
    if (_flingTicker.isActive) _flingTicker.stop();
    final begin = _resetBegin;
    final end = _resetEnd;
    if (_resetAnimation.isAnimating && begin != null && end != null) {
      // A glide keeps going, to the same place on the map.
      _setResetTween(resized(begin), resized(end));
      _onResetTick();
    } else {
      _controller.value = resized(_controller.value);
    }
  }

  /// Centres the radar-relative point [eastKm], [northKm] at [zoom] (1:
  /// the range fits the shorter side), as `darxen-render --zoom
  /// --center-km` frames a picture. Before layout it does nothing.
  void showKm(double zoom, double eastKm, double northKm) {
    final size = _laidOutSize;
    if (size == null) return;
    _stopMotion();
    final scale = zoom.clamp(_minScale, widget.maxScale);
    final pxPerKm = scale * size.shortestSide / 2 / _maxRangeKm;
    final centre = size.center(Offset.zero);
    _setView(
      scale,
      centre - centre * scale - Offset(eastKm, -northKm) * pxPerKm,
    );
  }

  /// Fits the shown frame's range to the view, centred on the radar.
  void _resetView() {
    final size = context.size;
    final frameRange = _frameRangeKm;
    if (widget.filePath == null) return animateTo(_homeView());
    if (size == null || frameRange == null)
      return animateTo(Matrix4.identity());
    final scale = _maxRangeKm / frameRange;
    final centre = size.center(Offset.zero);
    animateTo(viewMatrix(scale, centre - centre * scale));
  }

  /// Animates the view to [target] (a uniform scale + translation) over
  /// [duration] (default [RadarViewport.resetDuration]). New input stops it.
  void animateTo(Matrix4 target, {Duration? duration}) {
    _stopMotion();
    _resetAnimation.duration = duration ?? widget.resetDuration;
    _setResetTween(_controller.value.clone(), target);
    _resetAnimation.forward(from: 0);
  }

  @override
  Widget build(BuildContext context) {
    final picker = SitePickerScope.maybeOf(context);
    final sitesShown = _sitesShownWith(picker);
    final warningsShown = _warnings?.visible ?? false;
    final stormsShown =
        (_storms?.visible ?? false) && (_storms?.available ?? false);
    final statusFeed = SiteStatusScope.maybeOf(context);
    final tooltipSite = _tooltipSite;
    final tooltip = _tooltip == null || tooltipSite == null
        ? _tooltip
        : [
            ..._tooltip!,
            ...tooltipStatusLines(
              statusFeed,
              tooltipSite,
              quiet: statusFeed?.quietSite == tooltipSite,
              now: clock.now().millisecondsSinceEpoch ~/ 1000,
            ),
          ];
    final hoverPoint = _hoverPoint;
    final camera3D = _camera3D;
    // Opaque hit testing: gestures register anywhere in the viewport, even
    // where (or before) the radar has painted nothing.
    final viewport = Listener(
      behavior: HitTestBehavior.opaque,
      onPointerSignal: _onPointerSignal,
      child: MouseRegion(
        cursor: tooltip != null ? SystemMouseCursors.click : MouseCursor.defer,
        onHover: sitesShown || _location != null ? _onHover : null,
        onExit: (_) => _setHover(null, null),
        child: GestureDetector(
          behavior: HitTestBehavior.opaque,
          onDoubleTap: _resetView,
          // Only with a site picker, warnings or storms to tell: a tap
          // handler delays single taps by the double-tap timeout.
          onTapUp:
              (picker != null && sitesShown) || warningsShown || stormsShown
              ? _onTapUp
              : null,
          child: PanZoomDetector(
            onStart: _onScaleStart,
            onUpdate: _onScaleUpdate,
            onEnd: _onScaleEnd,
            // Pan/zoom repaints stay inside the radar's own layer. In 3D, it
            // is also the ground image ([_capture]).
            child: RepaintBoundary(
              key: _groundKey,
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
                onCities: (cities) => _cities = cities,
                sweeps: widget.sweeps,
                showSweep: widget.showSweep,
                smooth: widget.smooth,
                mapCenter: widget.mapCenter,
                location: _locationMarker(),
              ),
            ),
          ),
        ),
      ),
    );
    // Always the same Stack, with the tooltip as an optional second child:
    // wrapping the viewport only while hovering would remount the RadarView
    // beneath and reload its map.
    return LayoutBuilder(
      builder: (context, constraints) {
        _onLayout(constraints.biggest);
        return Stack(
          fit: StackFit.expand,
          alignment: Alignment.topLeft,
          children: [
            viewport,
            if (_in3D && camera3D != null)
              Positioned.fill(
                child: Storm3DView(
                  key: ValueKey(camera3D),
                  initialCamera: camera3D,
                  heights: _frameEpoch == null
                      ? null
                      : _storm3d?.heightsFor(_frameEpoch!),
                  ground: _ground,
                  mode: _storm3d?.mode ?? Storm3DMode.echoTops,
                  volume: _storm3d?.volume,
                  volumeStatus:
                      _storm3d?.volumeStatus ?? Storm3DVolumeStatus.off,
                  onMode: _storm3d?.setMode,
                  surfaces: _storm3d?.surfaces ?? storm3dSurfaceDbz,
                  onSurface: _storm3d?.toggleSurface,
                  exaggeration: _storm3d?.exaggeration ?? storm3dExaggeration,
                  onExaggeration: _storm3d?.setExaggeration,
                  underInfo: true,
                ),
              ),
            if (!_in3D && tooltip != null && hoverPoint != null)
              Positioned(
                left: hoverPoint.dx + 14,
                top: hoverPoint.dy + 16,
                child: IgnorePointer(child: SiteTooltip(lines: tooltip)),
              ),
          ],
        );
      },
    );
  }
}

/// The hovered site's name and the position under the cursor, and its
/// status: lines wider than [maxWidth] (a long notice) wrap.
class SiteTooltip extends StatelessWidget {
  const SiteTooltip({super.key, required this.lines});

  final List<String> lines;

  /// Widest the tooltip grows before its lines wrap.
  static const maxWidth = 420.0;

  @override
  Widget build(BuildContext context) {
    return DecoratedBox(
      key: const Key('siteTooltip'),
      decoration: BoxDecoration(
        color: const Color(0xE6101418),
        border: Border.all(color: const Color(0x6600D8FF)),
        borderRadius: BorderRadius.circular(4),
      ),
      child: ConstrainedBox(
        constraints: const BoxConstraints(maxWidth: maxWidth),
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
                  textWidthBasis: TextWidthBasis.longestLine,
                  style: TextStyle(
                    color: i == 0
                        ? const Color(0xFFF2F2F2)
                        : const Color(0xFFB0B8C0),
                    fontSize: i == 0 ? 12.5 : 11.5,
                    fontWeight: i == 0 ? FontWeight.w600 : FontWeight.normal,
                  ),
                ),
            ],
          ),
        ),
      ),
    );
  }
}

double _haversineKm(double lat1, double lon1, double lat2, double lon2) {
  double rad(double d) => d * math.pi / 180;
  final a =
      math.pow(math.sin(rad(lat2 - lat1) / 2), 2) +
      math.cos(rad(lat1)) *
          math.cos(rad(lat2)) *
          math.pow(math.sin(rad(lon2 - lon1) / 2), 2);
  return 2 * 6371 * math.asin(math.min(1, math.sqrt(a)));
}
