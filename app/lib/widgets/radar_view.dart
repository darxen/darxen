import 'dart:async';
import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/widgets.dart';

import '../src/rust/api/radar.dart';

/// Renders one Level III radial product, centred, with the outermost range
/// bin touching the shorter side of the widget.
///
/// Pass a file path, or `mock://` for the synthetic frame generated in Rust.
class RadarView extends StatefulWidget {
  const RadarView(this.filePath, {super.key});

  final String filePath;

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
    if (oldWidget.filePath != widget.filePath) {
      _load();
    }
  }

  Future<void> _load() async {
    final generation = ++_generation;
    try {
      final layer = await RadarLayer.load(widget.filePath);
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
    return CustomPaint(
      painter: RadarPainter(layer),
      size: Size.infinite,
    );
  }
}

/// GPU resources for one [RadarFrame]: the shader instance and its two textures.
class RadarLayer {
  RadarLayer._(this.frame, this.shader, this.radialImage, this.paletteImage)
      : _resolution = shader.getUniformVec2('u_resolution'),
        _numRadials = shader.getUniformFloat('u_num_radials'),
        _numBins = shader.getUniformFloat('u_num_bins'),
        _maxRangePx = shader.getUniformFloat('u_max_range_px'),
        _radialTexture = shader.getImageSampler('u_radial_texture'),
        _paletteTexture = shader.getImageSampler('u_palette_texture') {
    // Only the canvas-dependent uniforms change between paints.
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

  final ui.UniformVec2Slot _resolution;
  final ui.UniformFloatSlot _numRadials;
  final ui.UniformFloatSlot _numBins;
  final ui.UniformFloatSlot _maxRangePx;
  final ui.ImageSamplerSlot _radialTexture;
  final ui.ImageSamplerSlot _paletteTexture;

  /// Sets the canvas-dependent uniforms: the radar is centred and its last
  /// range bin touches the shorter side of the canvas.
  void bindCanvas(Size size) {
    _resolution.set(size.width, size.height);
    _maxRangePx.set(size.shortestSide / 2);
  }

  static Future<RadarLayer> load(String filePath) async {
    final program = await _program;
    final frame = await parseRadarFile(path: filePath);

    final radialImage = await _imageFromRgba(
      frame.radialBytes,
      frame.numBins,
      frame.numRadials,
    );
    final ui.Image paletteImage;
    try {
      paletteImage = await _imageFromRgba(
        _splitPalette(frame.paletteRgba),
        256,
        2,
      );
    } catch (_) {
      radialImage.dispose();
      rethrow;
    }
    return RadarLayer._(frame, program.fragmentShader(), radialImage, paletteImage);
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

/// Draws [RadarLayer] with one full-canvas rectangle; all polar math is in the shader.
class RadarPainter extends CustomPainter {
  RadarPainter(this.layer);

  final RadarLayer layer;

  @override
  void paint(Canvas canvas, Size size) {
    layer.bindCanvas(size);
    canvas.drawRect(Offset.zero & size, Paint()..shader = layer.shader);
  }

  @override
  bool shouldRepaint(RadarPainter oldDelegate) => !identical(oldDelegate.layer, layer);
}
