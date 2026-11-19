import 'dart:async';
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart';

import '../src/rust/api/radar.dart';
import 'city_painter.dart';
import 'overlay_painter.dart';
import 'radar_geometry.dart';

/// Renders one Level III radial product, centred, with the outermost range
/// bin touching the shorter side of the widget.
///
/// Pass a file path, or `mock://` for the synthetic frame generated in Rust.
/// Layers are projected around the product's radar site and drawn bottom to
/// top: radar, then [overlays] in list order, then [cities]. [view] (e.g. a
/// `TransformationController`) pans and zooms every layer together; it
/// repaints without rebuilding.
class RadarView extends StatefulWidget {
  const RadarView(
    this.filePath, {
    super.key,
    this.overlays = const [],
    this.cities,
    this.view,
    this.onFrame,
  });

  final String filePath;
  final List<OverlayStyle> overlays;
  final CityStyle? cities;
  final ValueListenable<Matrix4>? view;

  /// Called with each newly decoded frame once it is on screen.
  final ValueChanged<RadarFrame>? onFrame;

  @override
  State<RadarView> createState() => _RadarViewState();
}

class _RadarViewState extends State<RadarView> {
  RadarSweepResource? _sweep;
  String? _sweepPath;
  SiteMapResource? _site;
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
    if (oldWidget.filePath != widget.filePath ||
        !listEquals(oldWidget.overlays, widget.overlays) ||
        oldWidget.cities != widget.cities) {
      _load();
    }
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

    try {
      final reusedSweep = path == _sweepPath ? _sweep : null;
      final frame = reusedSweep?.frame ?? await parseRadarFile(path: path);
      // Bail before any GPU upload or map projection for a superseded load.
      if (stale()) return;

      final site = _site;
      final reusedSite =
          site != null && site.matches(frame, overlays: overlays, cities: cities) ? site : null;

      // Texture upload and map projection run concurrently. If either fails,
      // release whatever the other produced and surface the first error.
      final RadarSweepResource? newSweep;
      final SiteMapResource? newSite;
      try {
        (newSweep, newSite) = await (
          reusedSweep == null ? RadarSweepResource.create(frame) : Future<RadarSweepResource?>.value(),
          reusedSite == null
              ? SiteMapResource.load(frame, overlays: overlays, cities: cities)
              : Future<SiteMapResource?>.value(),
        ).wait;
      } on ParallelWaitError<(RadarSweepResource?, SiteMapResource?), (AsyncError?, AsyncError?)> catch (e) {
        e.values.$1?.dispose();
        e.values.$2?.dispose();
        final first = e.errors.$1 ?? e.errors.$2!;
        Error.throwWithStackTrace(first.error, first.stackTrace);
      }

      if (stale()) {
        newSweep?.dispose();
        newSite?.dispose();
        return;
      }
      setState(() {
        if (newSweep != null) {
          _sweep?.dispose();
          _sweep = newSweep;
          _sweepPath = path;
        }
        if (newSite != null) {
          _site?.dispose();
          _site = newSite;
        }
        _error = null;
      });
      if (newSweep != null) widget.onFrame?.call(newSweep.frame);
    } catch (error) {
      if (stale()) return;
      setState(() => _error = error);
    }
  }

  @override
  void dispose() {
    _generation++;
    _sweep?.dispose();
    _site?.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final error = _error;
    if (error != null) {
      return Center(
        child: Text(
          'Radar load failed: $error',
          textDirection: TextDirection.ltr,
          style: const TextStyle(color: Color(0xFFFF6E6E)),
        ),
      );
    }
    final sweep = _sweep;
    final site = _site;
    if (sweep == null || site == null) {
      return const SizedBox.expand();
    }
    // Every layer maps km to pixels with the sweep's range, so they align.
    final maxRangeKm = sweep.frame.maxRangeKm;
    final cities = site.cities;
    return Stack(
      fit: StackFit.expand,
      alignment: Alignment.topLeft,
      children: [
        CustomPaint(painter: RadarPainter(sweep, view: widget.view), size: Size.infinite),
        if (site.overlays.isNotEmpty)
          CustomPaint(
            painter: OverlayPainter(
              overlays: site.overlays,
              maxRangeKm: maxRangeKm,
              view: widget.view,
            ),
          ),
        if (cities != null)
          CustomPaint(
            painter: CityPainter(layer: cities, maxRangeKm: maxRangeKm, view: widget.view),
          ),
      ],
    );
  }
}

/// Map layers projected around one radar site, independent of any sweep.
///
/// Kept across sweeps and products from the same site, so loop playback and
/// product switches do not re-project shapefiles or re-lay-out city labels.
class SiteMapResource {
  SiteMapResource._(
    this.siteLat,
    this.siteLon,
    this.maxRangeKm,
    this.overlayStyles,
    this.cityStyle,
    this.overlays,
    this.cities,
  );

  /// Site coordinates closer than this (degrees, ≈ 11 m) are the same site.
  static const siteToleranceDeg = 1e-4;

  /// Ranges closer than this (km) are the same projection range.
  static const rangeToleranceKm = 1e-3;

  final double siteLat;
  final double siteLon;
  final double maxRangeKm;
  final List<OverlayStyle> overlayStyles;
  final CityStyle? cityStyle;
  final List<ProjectedOverlay> overlays;
  final CityLayer? cities;

  /// True if this resource can draw the map for [frame] with these styles.
  bool matches(
    RadarFrame frame, {
    required List<OverlayStyle> overlays,
    required CityStyle? cities,
  }) =>
      (frame.siteLat - siteLat).abs() <= siteToleranceDeg &&
      (frame.siteLon - siteLon).abs() <= siteToleranceDeg &&
      (frame.maxRangeKm - maxRangeKm).abs() <= rangeToleranceKm &&
      listEquals(overlays, overlayStyles) &&
      cities == cityStyle;

  static Future<SiteMapResource> load(
    RadarFrame frame, {
    required List<OverlayStyle> overlays,
    required CityStyle? cities,
  }) async {
    final siteLat = frame.siteLat;
    final siteLon = frame.siteLon;
    final maxRangeKm = frame.maxRangeKm;
    try {
      final (projected, cityLayer) = await (
        Future.wait([
          for (final style in overlays)
            ProjectedOverlay.load(style, siteLat: siteLat, siteLon: siteLon, maxRangeKm: maxRangeKm),
        ]),
        cities == null
            ? Future<CityLayer?>.value()
            : CityLayer.load(cities, siteLat: siteLat, siteLon: siteLon, maxRangeKm: maxRangeKm),
      ).wait;
      return SiteMapResource._(
        siteLat,
        siteLon,
        maxRangeKm,
        List.unmodifiable(overlays),
        cities,
        projected,
        cityLayer,
      );
    } on ParallelWaitError<(List<ProjectedOverlay>?, CityLayer?), (AsyncError?, AsyncError?)> catch (e) {
      e.values.$2?.dispose();
      final first = e.errors.$1 ?? e.errors.$2!;
      Error.throwWithStackTrace(first.error, first.stackTrace);
    }
  }

  void dispose() {
    cities?.dispose();
  }
}

/// Everything the GPU needs to draw one [RadarFrame]: the shader instance and
/// its two textures.
class RadarSweepResource {
  RadarSweepResource._(this.frame, this.shader, this.radialImage, this.paletteImage)
      : _origin = shader.getUniformVec2('u_origin'),
        _pxPerKm = shader.getUniformFloat('u_px_per_km'),
        _maxRangeKm = shader.getUniformFloat('u_max_range_km'),
        _numRadials = shader.getUniformFloat('u_num_radials'),
        _numBins = shader.getUniformFloat('u_num_bins'),
        _radialTexture = shader.getImageSampler('u_radial_texture'),
        _paletteTexture = shader.getImageSampler('u_palette_texture') {
    // Only the view uniforms change between paints.
    _maxRangeKm.set(frame.maxRangeKm);
    _numRadials.set(frame.numRadials.toDouble());
    _numBins.set(frame.numBins.toDouble());
    _radialTexture.set(radialImage);
    _paletteTexture.set(paletteImage);
  }

  static final Future<ui.FragmentProgram> _program =
      ui.FragmentProgram.fromAsset('shaders/radar.frag');

  final RadarFrame frame;
  final ui.FragmentShader shader;
  final ui.Image radialImage;
  final ui.Image paletteImage;

  final ui.UniformVec2Slot _origin;
  final ui.UniformFloatSlot _pxPerKm;
  final ui.UniformFloatSlot _maxRangeKm;
  final ui.UniformFloatSlot _numRadials;
  final ui.UniformFloatSlot _numBins;
  final ui.ImageSamplerSlot _radialTexture;
  final ui.ImageSamplerSlot _paletteTexture;

  /// Sets the view uniforms from the shared km ↔ screen mapping.
  void bindGeometry(RadarGeometry geometry) {
    _origin.set(geometry.origin.dx, geometry.origin.dy);
    _pxPerKm.set(geometry.pxPerKm);
  }

  /// Uploads [frame]'s textures and binds a new shader instance. On failure,
  /// everything created so far is released before the error propagates.
  static Future<RadarSweepResource> create(RadarFrame frame) async {
    final program = await _program;
    final (radialImage, paletteImage) = await (
      _imageFromRgba(frame.radialBytes, frame.numBins, frame.numRadials),
      _imageFromRgba(_splitPalette(frame.paletteRgba), 256, 2),
    ).wait.onError<ParallelWaitError<(ui.Image?, ui.Image?), (AsyncError?, AsyncError?)>>((e, _) {
      e.values.$1?.dispose();
      e.values.$2?.dispose();
      final first = e.errors.$1 ?? e.errors.$2!;
      Error.throwWithStackTrace(first.error, first.stackTrace);
    });
    ui.FragmentShader? shader;
    try {
      shader = program.fragmentShader();
      return RadarSweepResource._(frame, shader, radialImage, paletteImage);
    } catch (_) {
      shader?.dispose();
      radialImage.dispose();
      paletteImage.dispose();
      rethrow;
    }
  }

  void dispose() {
    shader.dispose();
    radialImage.dispose();
    paletteImage.dispose();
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

  static Future<ui.Image> _imageFromRgba(Uint8List pixels, int width, int height) {
    final expected = width * height * 4;
    if (pixels.length != expected) {
      throw ArgumentError.value(pixels.length, 'pixel bytes', 'expected $expected');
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
  RadarPainter(this.sweep, {this.view}) : super(repaint: view);

  final RadarSweepResource sweep;
  final ValueListenable<Matrix4>? view;

  @override
  void paint(Canvas canvas, Size size) {
    final matrix = view?.value ?? Matrix4.identity();
    final geometry = RadarGeometry.fromView(size, sweep.frame.maxRangeKm, matrix);
    // Zoomed out, most of the canvas is beyond range: don't shade it.
    final area = (Offset.zero & size)
        .intersect(Rect.fromCircle(center: geometry.origin, radius: geometry.rangeRadiusPx));
    if (area.width <= 0 || area.height <= 0) return;
    sweep.bindGeometry(geometry);
    canvas.drawRect(area, Paint()..shader = sweep.shader);
  }

  @override
  bool shouldRepaint(RadarPainter oldDelegate) =>
      !identical(oldDelegate.sweep, sweep) || oldDelegate.view != view;
}
