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
  });

  final String filePath;
  final List<OverlayStyle> overlays;
  final CityStyle? cities;
  final ValueListenable<Matrix4>? view;

  @override
  State<RadarView> createState() => _RadarViewState();
}

class _RadarViewState extends State<RadarView> {
  RadarLayer? _layer;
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

  Future<void> _load() async {
    final generation = ++_generation;
    try {
      final layer = await RadarLayer.load(
        widget.filePath,
        overlays: widget.overlays,
        cities: widget.cities,
      );
      if (!mounted || generation != _generation) {
        layer.dispose();
        return;
      }
      setState(() {
        _layer?.dispose();
        _layer = layer;
        _error = null;
      });
    } catch (error) {
      if (!mounted || generation != _generation) return;
      setState(() => _error = error);
    }
  }

  @override
  void dispose() {
    _generation++;
    _layer?.dispose();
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
    final layer = _layer;
    if (layer == null) {
      return const SizedBox.expand();
    }
    final maxRangeKm = layer.frame.maxRangeKm;
    final cities = layer.cities;
    return Stack(
      fit: StackFit.expand,
      alignment: Alignment.topLeft,
      children: [
        CustomPaint(painter: RadarPainter(layer, view: widget.view), size: Size.infinite),
        if (layer.overlays.isNotEmpty)
          CustomPaint(
            painter: OverlayPainter(
              overlays: layer.overlays,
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

/// Everything needed to draw one [RadarFrame]: the shader instance, its two
/// textures, and the map layers projected around the frame's radar site.
class RadarLayer {
  RadarLayer._(
    this.frame,
    this.shader,
    this.radialImage,
    this.paletteImage,
    this.overlays,
    this.cities,
  )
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
  final List<ProjectedOverlay> overlays;
  final CityLayer? cities;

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

  static Future<RadarLayer> load(
    String filePath, {
    List<OverlayStyle> overlays = const [],
    CityStyle? cities,
  }) async {
    final program = await _program;
    final frame = await parseRadarFile(path: filePath);
    final projectedOverlays = Future.wait([
      for (final style in overlays)
        ProjectedOverlay.load(
          style,
          siteLat: frame.siteLat,
          siteLon: frame.siteLon,
          maxRangeKm: frame.maxRangeKm,
        ),
    ]);
    final cityLayer = cities == null
        ? Future<CityLayer?>.value()
        : CityLayer.load(
            cities,
            siteLat: frame.siteLat,
            siteLon: frame.siteLon,
            maxRangeKm: frame.maxRangeKm,
          );

    // Texture decoding and map projection run concurrently. If any part
    // fails, release whatever did load and surface the first real error.
    try {
      final (radialImage, paletteImage, loadedOverlays, loadedCities) = await (
        _imageFromRgba(frame.radialBytes, frame.numBins, frame.numRadials),
        _imageFromRgba(_splitPalette(frame.paletteRgba), 256, 2),
        projectedOverlays,
        cityLayer,
      ).wait;
      return RadarLayer._(
        frame,
        program.fragmentShader(),
        radialImage,
        paletteImage,
        loadedOverlays,
        loadedCities,
      );
    } on ParallelWaitError<(ui.Image?, ui.Image?, List<ProjectedOverlay>?, CityLayer?),
        (AsyncError?, AsyncError?, AsyncError?, AsyncError?)> catch (e) {
      e.values.$1?.dispose();
      e.values.$2?.dispose();
      e.values.$4?.dispose();
      final first = e.errors.$1 ?? e.errors.$2 ?? e.errors.$3 ?? e.errors.$4!;
      Error.throwWithStackTrace(first.error, first.stackTrace);
    }
  }

  void dispose() {
    shader.dispose();
    radialImage.dispose();
    paletteImage.dispose();
    cities?.dispose();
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

/// Draws [RadarLayer] with one full-canvas rectangle; all polar math is in the
/// shader, so radials stay sharp at any zoom.
class RadarPainter extends CustomPainter {
  RadarPainter(this.layer, {this.view}) : super(repaint: view);

  final RadarLayer layer;
  final ValueListenable<Matrix4>? view;

  @override
  void paint(Canvas canvas, Size size) {
    final matrix = view?.value ?? Matrix4.identity();
    layer.bindGeometry(RadarGeometry.fromView(size, layer.frame.maxRangeKm, matrix));
    canvas.drawRect(Offset.zero & size, Paint()..shader = layer.shader);
  }

  @override
  bool shouldRepaint(RadarPainter oldDelegate) =>
      !identical(oldDelegate.layer, layer) || oldDelegate.view != view;
}
