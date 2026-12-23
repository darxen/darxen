import 'dart:async';
import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';
import 'package:flutter/scheduler.dart';
import 'package:flutter/widgets.dart';

import '../src/perf.dart';
import '../src/rust/api/live.dart' show LiveErrorKind;
import '../src/rust/api/overlay.dart' show CityPoint;
import '../src/rust/api/radar.dart';
import '../src/site_status.dart';
import '../src/storm_feed.dart';
import '../src/warning_feed.dart';
import 'city_painter.dart';
import 'frame_errors.dart';
import 'location_layer.dart';
import 'overlay_painter.dart';
import 'radar_geometry.dart';
import 'site_layer.dart';
import 'storm_painter.dart';
import 'sweep_cache.dart';
import 'warning_painter.dart';

/// Renders one Level III radial product, centred, with the outermost range
/// bin touching the shorter side of the widget.
///
/// Pass a file path, or `mock://` for the synthetic frame generated in Rust.
/// Layers are projected around the product's radar site and drawn bottom to
/// top: radar, then [overlays] in list order, then [cities], then the radar
/// [sites] (while [showSites]). [view] (e.g. a
/// `TransformationController`) pans and zooms every layer together; it
/// repaints without rebuilding.
class RadarView extends StatefulWidget {
  const RadarView(
    this.filePath, {
    super.key,
    this.overlays = const [],
    this.cities,
    this.sites,
    this.showSites = true,
    this.siteInteraction,
    this.siteLookup = const FfiSiteLookup(),
    this.view,
    this.viewRangeKm,
    this.onFrame,
    this.onCities,
    this.sweeps,
    this.showSweep = true,
    this.smooth = false,
    this.mapCenter,
    this.location,
  });

  /// The Level III file to draw; `null` draws the map alone, around
  /// [mapCenter].
  final String? filePath;

  /// Where a map without a file is centred (lat, lon), as if a radar were
  /// there: the national map.
  final (double, double)? mapCenter;

  /// The user's location, drawn above cities and below sites.
  final LocationMarker? location;

  /// `false` skips the radar layer: the map, sites and view stay as they
  /// are (the sweep is still loaded, for its site and range).
  final bool showSweep;

  /// Colours each pixel from the value interpolated between the four
  /// nearest bins, so echo edges and colour bands are smooth curves; frames
  /// that can't be smoothed (HCA's classes) draw as measured. Toggling only
  /// changes a uniform.
  final bool smooth;
  final List<OverlayStyle> overlays;
  final CityStyle? cities;

  /// Radar site pips and labels, projected with the map; `null` for none.
  final SiteStyle? sites;

  /// Draws [sites] (hiding them keeps the projected layer, so showing them
  /// again is instant).
  final bool showSites;

  /// The hovered site, and where sites were drawn (for hit-testing).
  final SiteInteraction? siteInteraction;
  final SiteLookup siteLookup;
  final ValueListenable<Matrix4>? view;

  /// The range [view]'s zoom 1 fits to the shorter side; every layer maps
  /// km to pixels with it. `null` uses the sweep's own range. A viewport
  /// fixes it so that frames with other ranges keep the scale.
  final double? viewRangeKm;

  /// Where sweeps come from when set (a loop's preloaded frames): a frame
  /// already in the cache is swapped in without waiting, and the cache, not
  /// this view, owns and releases the sweeps. Without one, each file is
  /// decoded and uploaded here and released when replaced.
  final SweepCache<RadarSweepResource>? sweeps;

  /// Called with each newly decoded frame once it is on screen.
  final ValueChanged<RadarFrame>? onFrame;

  /// Called with the cities around the radar (km from it) whenever the
  /// map's site changes; empty without a city layer.
  final ValueChanged<List<CityPoint>>? onCities;

  @override
  State<RadarView> createState() => _RadarViewState();
}

class _RadarViewState extends State<RadarView> {
  RadarSweepResource? _sweep;
  String? _sweepPath;
  SiteMapResource? _site;

  /// The map being loaded, shared by the loads that need it: a newer frame
  /// from the same radar must not start its map over.
  SiteMapLoad? _siteLoad;
  Object? _error;
  int _generation = 0;

  @override
  void initState() {
    super.initState();
    _load();
  }

  @override
  void didUpdateWidget(RadarView oldWidget) {
    super.didUpdateWidget(oldWidget);
    final mapChanged =
        !listEquals(oldWidget.overlays, widget.overlays) ||
        oldWidget.cities != widget.cities ||
        oldWidget.sites != widget.sites;
    if (oldWidget.filePath != widget.filePath ||
        oldWidget.mapCenter != widget.mapCenter ||
        mapChanged) {
      // build() follows, so a ready sweep is on screen this frame.
      if (mapChanged || !_swapInReady()) _load();
    }
  }

  /// Shows a sweep the cache already holds, synchronously, when the loaded
  /// map fits it. Returns whether it did.
  bool _swapInReady() {
    final sweeps = widget.sweeps;
    final path = widget.filePath;
    if (path == null) return false;
    final sweep = sweeps?.ready(path);
    final site = _site;
    if (sweeps == null || sweep == null || site == null) return false;
    if (!site.matches(
      sweep.frame,
      overlays: widget.overlays,
      cities: widget.cities,
      sites: widget.sites,
    )) {
      return false;
    }
    _generation++; // supersedes any load in flight
    _sweep = sweep;
    _sweepPath = path;
    _error = null;
    sweeps.shown = path;
    final onFrame = widget.onFrame;
    if (onFrame != null) {
      // Listeners may rebuild ancestors: not during this build.
      SchedulerBinding.instance.addPostFrameCallback((_) {
        if (mounted && identical(_sweep, sweep)) onFrame(sweep.frame);
      });
    }
    return true;
  }

  /// The scale the map will be drawn at, over a radar reaching [rangeKm].
  double _pxPerKm(double rangeKm) {
    final box = context.findRenderObject();
    if (box is! RenderBox || !box.hasSize || box.size.isEmpty) {
      return SiteMapRequest.likelyPxPerKm;
    }
    return SiteMapRequest._lastPxPerKm = RadarGeometry.fromView(
      box.size,
      widget.viewRangeKm ?? rangeKm,
      widget.view?.value ?? Matrix4.identity(),
    ).pxPerKm;
  }

  /// The map around (`lat`, `lon`) in the widget's styles, with what
  /// [pxPerKm] draws: one of the last few shown, the one already
  /// on its way ([_siteLoad], or [SiteMapResource.prefetch]ed), or a new one.
  /// [_siteLoad] owns it until it is installed.
  Future<SiteMapResource> _loadSite(double lat, double lon, double pxPerKm) {
    final request = SiteMapRequest(
      lat,
      lon,
      overlays: widget.overlays,
      cities: widget.cities,
      sites: widget.sites,
      siteLookup: widget.siteLookup,
      pxPerKm: pxPerKm,
    );
    final current = _siteLoad;
    final SiteMapLoad load;
    if (current != null && current.request.serves(request)) {
      load = current;
    } else {
      current?.discard();
      load = _siteLoad = SiteMapResource.take(request);
      load.future.then<void>(
        (_) {},
        onError: (Object _) {
          if (identical(_siteLoad, load)) _siteLoad = null; // may be retried
        },
      );
    }
    return load.future.then((site) async {
      await site.prepare(pxPerKm);
      return site;
    });
  }

  /// Puts [site] on screen in place of the last one (call in `setState`).
  void _installSite(SiteMapResource site) {
    _siteLoad = null;
    final last = _site;
    _site = site;
    if (last != null && !identical(last, site)) SiteMapResource.keep(last);
    widget.onCities?.call(site.cities?.cities ?? const []);
    // The layers a zoom will show, once nothing else is happening.
    final pxPerKm = _pxPerKm(460);
    SchedulerBinding.instance.scheduleTask(() {
      if (mounted && identical(_site, site)) {
        site.prepare(pxPerKm, hidden: true).ignore();
      }
    }, Priority.idle);
  }

  /// Loads whatever the current widget needs that is not already loaded.
  ///
  /// A new sweep from the same radar site (and range) keeps the projected map
  /// layers, their segment grids and the cities' laid-out labels; a map style
  /// change with the same file keeps the decoded sweep.
  Future<void> _load() async {
    final generation = ++_generation;
    bool stale() => !mounted || generation != _generation;
    final path = widget.filePath;
    final overlays = widget.overlays;
    final cities = widget.cities;
    final sites = widget.sites;

    final cache = widget.sweeps;
    if (path == null) return _loadMapOnly(generation);
    try {
      final reusedSweep = path == _sweepPath ? _sweep : null;
      final cachedSweep = reusedSweep == null
          ? await cache?.obtain(path)
          : null;
      final frame =
          reusedSweep?.frame ??
          cachedSweep?.frame ??
          await RadarSweepResource.parse(path);
      // Bail before any GPU upload or map projection for a superseded load.
      if (stale()) return;

      final site = _site;
      final reusedSite =
          site != null &&
              site.matches(
                frame,
                overlays: overlays,
                cities: cities,
                sites: sites,
              )
          ? site
          : null;

      // Texture upload and map projection run concurrently. If either fails,
      // release whatever the other produced and surface the first error.
      final RadarSweepResource? newSweep;
      final SiteMapResource? newSite;
      try {
        (newSweep, newSite) = await (
          reusedSweep == null && cachedSweep == null
              ? RadarSweepResource.create(frame)
              : Future<RadarSweepResource?>.value(cachedSweep),
          reusedSite == null
              ? _loadSite(
                  frame.siteLat,
                  frame.siteLon,
                  _pxPerKm(frame.maxRangeKm),
                )
              : Future<SiteMapResource?>.value(),
        ).wait;
      } on ParallelWaitError<
        (RadarSweepResource?, SiteMapResource?),
        (AsyncError?, AsyncError?)
      > catch (e) {
        if (cachedSweep == null)
          e.values.$1?.dispose(); // the cache owns its sweeps
        final first = e.errors.$1 ?? e.errors.$2!;
        Error.throwWithStackTrace(first.error, first.stackTrace);
      }

      if (stale()) {
        if (cache == null) newSweep?.dispose();
        return;
      }
      if (cache == null) newSweep?.freeTexels();
      if (cachedSweep != null && !identical(cache!.ready(path), cachedSweep)) {
        // Evicted while the map loaded: start over (it reloads on demand).
        _load();
        return;
      }
      Perf.instant('radar', 'view_ready', {'new_map': newSite != null});
      setState(() {
        if (newSweep != null) {
          if (cache == null) _sweep?.dispose();
          _sweep = newSweep;
          _sweepPath = path;
          cache?.shown = path;
        }
        if (newSite != null) _installSite(newSite);
        _error = null;
      });
      if (newSweep != null) widget.onFrame?.call(newSweep.frame);
    } catch (error) {
      if (stale()) return;
      setState(() => _error = error);
    }
  }

  /// The map alone, around [RadarView.mapCenter].
  Future<void> _loadMapOnly(int generation) async {
    final center = widget.mapCenter;
    if (center == null) return;
    final (lat, lon) = center;
    final overlays = widget.overlays;
    final cities = widget.cities;
    final sites = widget.sites;
    final site = _site;
    if (site != null &&
        site.matchesAt(
          lat,
          lon,
          overlays: overlays,
          cities: cities,
          sites: sites,
        ))
      return;
    try {
      final loaded = await _loadSite(lat, lon, _pxPerKm(460));
      if (!mounted || generation != _generation) return;
      setState(() {
        _installSite(loaded);
        _error = null;
      });
    } catch (error) {
      if (mounted && generation == _generation) setState(() => _error = error);
    }
  }

  @override
  void dispose() {
    _generation++;
    if (widget.sweeps == null) _sweep?.dispose();
    _siteLoad?.discard();
    _site?.dispose();
    super.dispose();
  }

  /// The warnings at [sweep]'s scan time, when a [WarningScope] above shows
  /// any.
  WarningPainter? _warningPainter(
    RadarSweepResource? sweep,
    double maxRangeKm,
  ) {
    final layer = WarningScope.maybeOf(context);
    if (layer == null || !layer.visible || sweep == null || !widget.showSweep)
      return null;
    final frame = sweep.frame;
    final shapes = layer.shapesAt(
      frame.info.volumeScanEpoch.toInt(),
      frame.siteLat,
      frame.siteLon,
    );
    if (shapes.isEmpty) return null;
    return WarningPainter(
      shapes: shapes,
      maxRangeKm: maxRangeKm,
      view: widget.view,
    );
  }

  /// The storm scene of [sweep]'s volume, when a [StormScope] above shows
  /// one.
  StormPainter? _stormPainter(RadarSweepResource? sweep, double maxRangeKm) {
    final layer = StormScope.maybeOf(context);
    if (layer == null || sweep == null || !widget.showSweep) return null;
    final scene = layer.sceneFor(sweep.frame.info.volumeScanEpoch.toInt());
    if (scene == null) return null;
    return StormPainter(
      scene: scene,
      layers: layer.layers,
      maxRangeKm: maxRangeKm,
      view: widget.view,
    );
  }

  @override
  Widget build(BuildContext context) {
    final error = _error;
    if (error != null) {
      return Center(
        child: FrameErrorLine(
          error: FrameError(
            message: frameErrorMessage(
              kind: LiveErrorKind.badData,
              offline: false,
              hasFrames: false,
              name: widget.filePath ?? 'the radar file',
            )!,
            detail: '$error',
            kind: LiveErrorKind.badData,
            uri: widget.filePath,
          ),
        ),
      );
    }
    // A map alone draws no sweep, even one left from an earlier file.
    final sweep = widget.filePath == null ? null : _sweep;
    final site = _site;
    if ((sweep == null && widget.filePath != null) || site == null) {
      return const SizedBox.expand();
    }
    // Every layer maps km to pixels with the same range, so they align.
    final maxRangeKm = widget.viewRangeKm ?? sweep?.frame.maxRangeKm ?? 460;
    final location = widget.location;
    final cities = site.cities;
    final sites = widget.showSites ? site.sites : null;
    final mapOffsetKm = sweep == null
        ? Offset.zero
        : site.offsetKmFrom(sweep.frame.siteLat, sweep.frame.siteLon);
    return Stack(
      fit: StackFit.expand,
      alignment: Alignment.topLeft,
      children: [
        // Always this CustomPaint, painting nothing while the radar is
        // cleared, so the map layers' elements above it are kept.
        CustomPaint(
          painter: widget.showSweep && sweep != null
              ? RadarPainter(
                  sweep,
                  view: widget.view,
                  viewRangeKm: maxRangeKm,
                  smooth: widget.smooth,
                )
              : null,
          size: Size.infinite,
        ),
        // The map lines in their own layer: a new sweep repaints only the
        // radar beneath them, and the lines' recorded picture is reused
        // until the view or site changes.
        RepaintBoundary(
          child: site.overlays.isEmpty
              ? const SizedBox.expand()
              : CustomPaint(
                  painter: OverlayPainter(
                    overlays: site.overlays,
                    maxRangeKm: maxRangeKm,
                    view: widget.view,
                    devicePixelRatio:
                        MediaQuery.maybeDevicePixelRatioOf(context) ?? 1,
                    mapOffsetKm: mapOffsetKm,
                  ),
                  size: Size.infinite,
                ),
        ),
        // Warnings in effect at the frame's scan time, above the map lines
        // and below the labels; a new frame repaints only this layer.
        // Always this element (no painter without warnings).
        RepaintBoundary(
          child: CustomPaint(
            key: const Key('warningLayer'),
            painter: _warningPainter(sweep, maxRangeKm),
            size: Size.infinite,
          ),
        ),
        // The storm cells of the frame's volume, above the warnings.
        RepaintBoundary(
          child: CustomPaint(
            key: const Key('stormLayer'),
            painter: _stormPainter(sweep, maxRangeKm),
            size: Size.infinite,
          ),
        ),
        RepaintBoundary(
          child: cities == null
              ? const SizedBox.expand()
              : CustomPaint(
                  painter: CityPainter(
                    layer: cities,
                    maxRangeKm: maxRangeKm,
                    view: widget.view,
                    mapOffsetKm: mapOffsetKm,
                    sites: sites,
                  ),
                  size: Size.infinite,
                ),
        ),
        // Always this CustomPaint (no painter without a fix), so the site
        // layer above keeps its element.
        CustomPaint(
          key: const Key('locationLayer'),
          painter: location == null
              ? null
              : LocationPainter(
                  marker: location,
                  maxRangeKm: maxRangeKm,
                  view: widget.view,
                ),
          size: Size.infinite,
        ),
        // Sites above the map in a layer of their own: hovering one
        // repaints only the sites, not the map beneath.
        if (sites != null)
          RepaintBoundary(
            child: CustomPaint(
              painter: SitePainter(
                layer: sites,
                maxRangeKm: maxRangeKm,
                view: widget.view,
                mapOffsetKm: mapOffsetKm,
                interaction: widget.siteInteraction,
                // No dependency: the painter repaints when the feed changes.
                notices: SiteStatusScope.read(context),
              ),
              size: Size.infinite,
            ),
          ),
      ],
    );
  }
}

/// A map to load: where it is centred, and in what styles.
@immutable
class SiteMapRequest {
  const SiteMapRequest(
    this.lat,
    this.lon, {
    required this.overlays,
    required this.cities,
    this.sites,
    this.siteLookup = const FfiSiteLookup(),
    double? pxPerKm,
  }) : _pxPerKm = pxPerKm;

  /// The scale a map was last loaded for, or to begin with the one that fits
  /// a 460 km radar between the app's bars: a guess at the view to come, so
  /// that the level of detail it draws is the one loaded.
  static double get likelyPxPerKm {
    final last = _lastPxPerKm;
    if (last != null) return last;
    final view = ui.PlatformDispatcher.instance.implicitView;
    if (view == null || view.physicalSize.isEmpty) return 1;
    final size = view.physicalSize / view.devicePixelRatio;
    return math.max(100, math.min(size.width, size.height - _barsPx)) /
        (2 * 460);
  }

  static double? _lastPxPerKm;

  /// The toolbar and the loop controls, about.
  static const _barsPx = 100;

  /// The scale the map will first be drawn at.
  double get pxPerKm => _pxPerKm ?? likelyPxPerKm;
  final double? _pxPerKm;

  final double lat;
  final double lon;
  final List<OverlayStyle> overlays;
  final CityStyle? cities;
  final SiteStyle? sites;
  final SiteLookup siteLookup;

  /// Whether the map this asks for also does for [other].
  bool serves(SiteMapRequest other) =>
      (lat - other.lat).abs() <= SiteMapResource.mapToleranceDeg &&
      (lon - other.lon).abs() <= SiteMapResource.mapToleranceDeg &&
      listEquals(overlays, other.overlays) &&
      cities == other.cities &&
      sites == other.sites &&
      siteLookup == other.siteLookup;
}

/// A [SiteMapResource] on its way. Whoever holds this owns the result.
class SiteMapLoad {
  SiteMapLoad.start(this.request)
    : future = SiteMapResource.loadAt(
        request.lat,
        request.lon,
        overlays: request.overlays,
        cities: request.cities,
        sites: request.sites,
        siteLookup: request.siteLookup,
        pxPerKm: request.pxPerKm,
      ) {
    future.ignore(); // nobody may be waiting yet
  }

  /// A map already at hand.
  SiteMapLoad.done(this.request, SiteMapResource site)
    : future = SynchronousFuture(site);

  final SiteMapRequest request;
  final Future<SiteMapResource> future;

  /// Frees the map once it arrives: nobody wants it.
  void discard() => future.then((site) => site.dispose()).ignore();
}

/// Map layers projected around one radar site, independent of any sweep.
///
/// Kept across sweeps and products from the same site, whatever their range
/// (the map covers the whole hemisphere), so loop playback and product
/// switches do not re-project shapefiles or re-lay-out city labels.
class SiteMapResource {
  SiteMapResource(
    this.siteLat,
    this.siteLon,
    this.overlayStyles,
    this.cityStyle,
    this.overlays,
    this.cities, {
    this.siteStyle,
    this.sites,
    this.siteLookup = const FfiSiteLookup(),
  });

  /// Site coordinates closer than this (degrees, ≈ 11 m) are the same site.
  static const siteToleranceDeg = 1e-4;

  /// A map centred closer than this (degrees, ≈ 220 m) to a radar does for
  /// it, drawn shifted by [offsetKmFrom]. The site table's positions, which
  /// [prefetch] goes by, are within 0.0012° of the ones in the products.
  static const mapToleranceDeg = 2e-3;

  static SiteMapLoad? _prefetched;

  /// Starts loading the map around a radar about to be shown, before its
  /// first frame has arrived. The view that shows it picks it up; until then
  /// one map at most is held, the last asked for.
  static void prefetch(SiteMapRequest request) {
    final held = _prefetched;
    if (held != null && held.request.serves(request)) return;
    if (isKept(request)) return;
    held?.discard();
    final load = _prefetched = SiteMapLoad.start(request);
    load.future.then<void>(
      (_) {},
      onError: (Object _) {
        if (identical(_prefetched, load)) _prefetched = null;
      },
    );
  }

  /// The map for [request]: a [keep]t one, the [prefetch]ed one, or one that
  /// starts loading now. The caller owns it.
  static SiteMapLoad take(SiteMapRequest request) {
    final i = _kept.indexWhere((site) => site._serves(request));
    if (i >= 0) return SiteMapLoad.done(request, _kept.removeAt(i));
    final held = _prefetched;
    if (held != null && held.request.serves(request)) {
      _prefetched = null;
      return held;
    }
    return SiteMapLoad.start(request);
  }

  /// Maps no longer shown, the last one last.
  static final List<SiteMapResource> _kept = [];

  /// Whether [take] has a map for [request] without loading one.
  @visibleForTesting
  static bool isKept(SiteMapRequest request) =>
      _kept.any((site) => site._serves(request));

  /// How many maps [keep] holds.
  static const maxKept = 2;

  /// Takes a map just replaced, and holds it in case its site comes back:
  /// only the level of detail it was drawn at, about 1 MB.
  static void keep(SiteMapResource site) {
    for (final overlay in site.overlays) {
      overlay.trim();
    }
    _kept.add(site);
    while (_kept.length > maxKept) {
      _kept.removeAt(0).dispose();
    }
  }

  bool _serves(SiteMapRequest request) =>
      siteLookup == request.siteLookup &&
      matchesAt(
        request.lat,
        request.lon,
        overlays: request.overlays,
        cities: request.cities,
        sites: request.sites,
      );

  /// Loads the level of detail [pxPerKm] draws of each layer that shows at
  /// that scale, or with [hidden] of the others: what each will show first.
  Future<void> prepare(double pxPerKm, {bool hidden = false}) => Future.wait([
    for (final overlay in overlays)
      if (overlay.style.visibleAt(pxPerKm) != hidden) overlay.prepare(pxPerKm),
  ]);

  /// Where this map's centre lies from a radar at (`lat`, `lon`), km east
  /// and north: see [RadarGeometry.shiftedKm].
  Offset offsetKmFrom(double lat, double lon) {
    const kmPerDeg = 6371 * math.pi / 180;
    return Offset(
      (siteLon - lon) * math.cos(lat * math.pi / 180) * kmPerDeg,
      (siteLat - lat) * kmPerDeg,
    );
  }

  final double siteLat;
  final double siteLon;
  final List<OverlayStyle> overlayStyles;
  final CityStyle? cityStyle;
  final List<ProjectedOverlay> overlays;
  final CityLayer? cities;
  final SiteStyle? siteStyle;
  final SiteLayer? sites;
  final SiteLookup siteLookup;

  /// True if this resource can draw the map for [frame] with these styles.
  bool matches(
    RadarFrame frame, {
    required List<OverlayStyle> overlays,
    required CityStyle? cities,
    SiteStyle? sites,
  }) => matchesAt(
    frame.siteLat,
    frame.siteLon,
    overlays: overlays,
    cities: cities,
    sites: sites,
  );

  /// True if this resource can draw the map around (`lat`, `lon`) with
  /// these styles.
  bool matchesAt(
    double lat,
    double lon, {
    required List<OverlayStyle> overlays,
    required CityStyle? cities,
    SiteStyle? sites,
  }) =>
      (lat - siteLat).abs() <= mapToleranceDeg &&
      (lon - siteLon).abs() <= mapToleranceDeg &&
      listEquals(overlays, overlayStyles) &&
      cities == cityStyle &&
      sites == siteStyle;

  /// The map projected around (`siteLat`, `siteLon`), with the lines a view
  /// at [pxPerKm] draws.
  static Future<SiteMapResource> loadAt(
    double siteLat,
    double siteLon, {
    required List<OverlayStyle> overlays,
    required CityStyle? cities,
    SiteStyle? sites,
    SiteLookup siteLookup = const FfiSiteLookup(),
    double pxPerKm = 1,
  }) async {
    final span = Perf.begin('map', 'site_map');
    // Synchronous and cheap (a few hundred points), so it goes first: a
    // failure here leaves nothing to release.
    final siteLayer = sites == null
        ? null
        : Perf.syncSpan(
            'map',
            'site_layer',
            () => SiteLayer.load(
              sites,
              siteLat: siteLat,
              siteLon: siteLon,
              lookup: siteLookup,
            ),
          );
    final projected = [
      for (final style in overlays)
        ProjectedOverlay.around(style, siteLat: siteLat, siteLon: siteLon),
    ];
    try {
      final (_, cityLayer) = await (
        Future.wait([
          for (final overlay in projected)
            if (overlay.style.visibleAt(pxPerKm)) overlay.prepare(pxPerKm),
        ]),
        cities == null
            ? Future<CityLayer?>.value()
            : Perf.span(
                'map',
                'city_layer',
                () =>
                    CityLayer.load(cities, siteLat: siteLat, siteLon: siteLon),
              ),
      ).wait;
      span.end();
      return SiteMapResource(
        siteLat,
        siteLon,
        List.unmodifiable(overlays),
        cities,
        projected,
        cityLayer,
        siteStyle: sites,
        sites: siteLayer,
        siteLookup: siteLookup,
      );
    } on ParallelWaitError<
      (List<void>?, CityLayer?),
      (AsyncError?, AsyncError?)
    > catch (e) {
      e.values.$2?.dispose();
      for (final overlay in projected) {
        overlay.dispose();
      }
      siteLayer?.dispose();
      final first = e.errors.$1 ?? e.errors.$2!;
      Error.throwWithStackTrace(first.error, first.stackTrace);
    }
  }

  void dispose() {
    for (final overlay in overlays) {
      overlay.dispose();
    }
    cities?.dispose();
    sites?.dispose();
  }
}

/// Everything the GPU needs to draw one [RadarFrame]: the shader instance and
/// its two textures.
class RadarSweepResource {
  /// Sweeps created and not yet disposed (tests check caches release them).
  @visibleForTesting
  static int liveCount = 0;

  RadarSweepResource._(
    this.frame,
    this.shader,
    this.radialImage,
    this.paletteImage,
    this.codePaletteImage,
  ) : _origin = shader.getUniformVec2('u_origin'),
      _pxPerKm = shader.getUniformFloat('u_px_per_km'),
      _maxRangeKm = shader.getUniformFloat('u_max_range_km'),
      _numRadials = shader.getUniformFloat('u_num_radials'),
      _numBins = shader.getUniformFloat('u_num_bins'),
      _grid = shader.getUniformFloat('u_grid'),
      _cols = shader.getUniformFloat('u_cols'),
      _rows = shader.getUniformFloat('u_rows'),
      _cellKm = shader.getUniformFloat('u_cell_km'),
      _smooth = shader.getUniformFloat('u_smooth') {
    // Only the view uniforms change between paints.
    _maxRangeKm.set(frame.maxRangeKm);
    _numRadials.set(frame.numRadials.toDouble());
    _numBins.set(frame.numBins.toDouble());
    _grid.set(frame.grid ? 1 : 0);
    _cols.set(frame.cols.toDouble());
    _rows.set(frame.rows.toDouble());
    _cellKm.set(frame.cellKm);
    _smooth.set(0);
    // By index, in `radar.frag`'s order: the web has no named samplers
    // (`getImageSampler` throws there).
    shader
      ..setImageSampler(0, radialImage) // u_radial_texture
      ..setImageSampler(1, paletteImage) // u_palette_texture
      ..setImageSampler(2, codePaletteImage); // u_code_palette_texture
    liveCount++;
  }

  static final Future<ui.FragmentProgram> _program =
      ui.FragmentProgram.fromAsset('shaders/radar.frag');

  final RadarFrame frame;
  final ui.FragmentShader shader;
  final ui.Image radialImage;
  final ui.Image paletteImage;

  /// The palette by smoothing code, split like [paletteImage].
  final ui.Image codePaletteImage;

  final ui.UniformVec2Slot _origin;
  final ui.UniformFloatSlot _pxPerKm;
  final ui.UniformFloatSlot _maxRangeKm;
  final ui.UniformFloatSlot _numRadials;
  final ui.UniformFloatSlot _numBins;
  final ui.UniformFloatSlot _grid;
  final ui.UniformFloatSlot _cols;
  final ui.UniformFloatSlot _rows;
  final ui.UniformFloatSlot _cellKm;
  final ui.UniformFloatSlot _smooth;

  /// Sets the view uniforms from the shared km ↔ screen mapping, and
  /// whether to draw smoothed (only where [frame] can be).
  void bindGeometry(RadarGeometry geometry, {bool smooth = false}) {
    _origin.set(geometry.origin.dx, geometry.origin.dy);
    _pxPerKm.set(geometry.pxPerKm);
    _smooth.set(smooth && frame.smoothable ? 1 : 0);
  }

  /// Decodes the file at [path]; [args] go with its profiling span.
  static Future<RadarFrame> parse(String path, [Map<String, Object?>? args]) =>
      Perf.span('decode', 'ffi', () => parseRadarFile(path: path), {
        'path': path,
        ...?args,
      });

  /// [parse]s and uploads the file at [path], and frees the texels: only the
  /// GPU needs them from then on.
  static Future<RadarSweepResource> load(
    String path, [
    Map<String, Object?>? args,
  ]) async {
    final sweep = await create(await parse(path, args));
    sweep.freeTexels();
    return sweep;
  }

  /// Frees the CPU's copy of the texture.
  void freeTexels() => frame.radialBytes = Uint8List(0);

  /// Uploads [frame]'s textures and binds a new shader instance. On failure,
  /// everything created so far is released before the error propagates.
  static Future<RadarSweepResource> create(RadarFrame frame) async {
    final span = Perf.begin('gpu', 'upload', {
      'texture': '${frame.textureWidth}x${frame.textureHeight}',
    });
    final program = await _program;
    final (
      radialImage,
      paletteImage,
      codePaletteImage,
    ) = await (
      imageFromRgba(frame.radialBytes, frame.textureWidth, frame.textureHeight),
      imageFromRgba(_splitPalette(frame.paletteRgba), 256, 2),
      imageFromRgba(_splitPalette(frame.codePaletteRgba), 256, 2),
    ).wait.onError<
      ParallelWaitError<
        (ui.Image?, ui.Image?, ui.Image?),
        (AsyncError?, AsyncError?, AsyncError?)
      >
    >((e, _) {
      e.values.$1?.dispose();
      e.values.$2?.dispose();
      e.values.$3?.dispose();
      final first = e.errors.$1 ?? e.errors.$2 ?? e.errors.$3!;
      Error.throwWithStackTrace(first.error, first.stackTrace);
    });
    ui.FragmentShader? shader;
    try {
      shader = program.fragmentShader();
      span.end();
      Perf.once('startup', 'radar.first_uploaded');
      return RadarSweepResource._(
        frame,
        shader,
        radialImage,
        paletteImage,
        codePaletteImage,
      );
    } catch (_) {
      shader?.dispose();
      radialImage.dispose();
      paletteImage.dispose();
      codePaletteImage.dispose();
      rethrow;
    }
  }

  /// The texture's size, bytes.
  int get textureBytes => frame.textureWidth * frame.textureHeight * 4;

  void dispose() {
    shader.dispose();
    radialImage.dispose();
    paletteImage.dispose();
    codePaletteImage.dispose();
    liveCount--;
  }

  /// Splits straight-alpha RGBA into a 256 × 2 texture whose alpha channel is
  /// always 255 (row 0 = RGB, row 1 = alpha in R), so no premultiplication
  /// on upload can alter the colours.
  static Uint8List _splitPalette(Uint8List rgba) {
    if (rgba.length != 256 * 4) {
      throw ArgumentError.value(rgba.length, 'palette length', 'expected 1024');
    }
    final out = Uint8List(256 * 2 * 4);
    for (var i = 0; i < 256; i++) {
      final src = i * 4;
      final rgb = i * 4;
      final alpha = (256 + i) * 4;
      out[rgb] = rgba[src];
      out[rgb + 1] = rgba[src + 1];
      out[rgb + 2] = rgba[src + 2];
      out[rgb + 3] = 0xFF;
      out[alpha] = rgba[src + 3];
      out[alpha + 3] = 0xFF;
    }
    return out;
  }

  /// An image of straight RGBA [pixels], [width] × [height].
  static Future<ui.Image> imageFromRgba(
    Uint8List pixels,
    int width,
    int height,
  ) {
    final expected = width * height * 4;
    if (pixels.length != expected) {
      throw ArgumentError.value(
        pixels.length,
        'pixel bytes',
        'expected $expected',
      );
    }
    final completer = Completer<ui.Image>();
    ui.decodeImageFromPixels(
      pixels,
      width,
      height,
      ui.PixelFormat.rgba8888,
      completer.complete,
    );
    return completer.future;
  }
}

/// Draws a [RadarSweepResource] with one rectangle covering the visible part
/// of the range circle; all polar math is in the shader, so radials stay
/// sharp at any zoom.
class RadarPainter extends CustomPainter {
  RadarPainter(
    this.sweep, {
    this.view,
    double? viewRangeKm,
    this.smooth = false,
  }) : viewRangeKm = viewRangeKm ?? sweep.frame.maxRangeKm,
       super(repaint: view);

  final RadarSweepResource sweep;
  final ValueListenable<Matrix4>? view;

  /// The range the view's scale is measured against (see
  /// [RadarView.viewRangeKm]); the sweep still ends at its own range.
  final double viewRangeKm;

  /// Draws smoothed where the frame can be (see [RadarView.smooth]).
  final bool smooth;

  /// Paint calls so far, for tests that check which layers repaint.
  @visibleForTesting
  static int paintCount = 0;

  @override
  void paint(Canvas canvas, Size size) {
    paintCount++;
    if (Perf.enabled) _notePaint();
    final matrix = view?.value ?? Matrix4.identity();
    final geometry = RadarGeometry.fromView(size, viewRangeKm, matrix);
    // Zoomed out, most of the canvas is beyond range: don't shade it.
    final area = (Offset.zero & size).intersect(
      Rect.fromCircle(
        center: geometry.origin,
        radius: sweep.frame.maxRangeKm * geometry.pxPerKm,
      ),
    );
    if (area.width <= 0 || area.height <= 0) return;
    sweep.bindGeometry(geometry, smooth: smooth);
    canvas.drawRect(area, Paint()..shader = sweep.shader);
  }

  static int? _lastPainted;

  /// Marks the first paint of each new sweep (and of any sweep at all).
  void _notePaint() {
    final id = identityHashCode(sweep);
    if (id == _lastPainted) return;
    _lastPainted = id;
    Perf.once('startup', 'radar.first_paint');
    Perf.instant('radar', 'paint_new_sweep', {
      'product': sweep.frame.info.productCode,
      'scan': sweep.frame.info.volumeScanEpoch,
    });
  }

  @override
  bool shouldRepaint(RadarPainter oldDelegate) =>
      !identical(oldDelegate.sweep, sweep) ||
      oldDelegate.view != view ||
      oldDelegate.viewRangeKm != viewRangeKm ||
      oldDelegate.smooth != smooth;
}
