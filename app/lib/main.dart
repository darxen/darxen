import 'package:flutter/foundation.dart';
import 'package:material_ui/material_ui.dart';

import 'src/rust/api/annotation.dart';
import 'src/rust/frb_generated.dart';
import 'widgets/live_radar.dart';
import 'widgets/radar_info_overlay.dart';

/// Choose the product with `--dart-define=RADAR_FILE=...`:
/// * a Level III file path;
/// * `live://<site>[/<product>]` (e.g. `live://KTBW/N0Q`): the newest scans
///   from the NWS server, watched in the background and cached on disk so
///   restarts and offline runs reuse them (see `setRadarCacheDir`). The view
///   follows each new scan as it arrives;
/// * `mock://` (the default), a synthetic frame generated in Rust.
const radarFile = String.fromEnvironment('RADAR_FILE', defaultValue: 'mock://');

/// Times in the overlay: `--dart-define=TIME_DISPLAY=both|utc|local`
/// (default both). The `T` key cycles them at run time and `L` toggles the
/// colour legend.
const timeDisplay = String.fromEnvironment('TIME_DISPLAY', defaultValue: 'both');

Future<void> main() async {
  await RustLib.init();
  // Until a settings screen exists, the overlay config lives here.
  final config = ValueNotifier(
    defaultAnnotationConfig().copyWith(time: parseTimeDisplay(timeDisplay)),
  );
  runApp(DarxenApp(config: config));
}

class DarxenApp extends StatelessWidget {
  const DarxenApp({super.key, required this.config});

  final ValueNotifier<AnnotationConfig> config;

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: 'Darxen',
      home: Scaffold(
        backgroundColor: const Color(0xFF101418),
        body: RadarInfoShortcuts(
          config: config,
          child: radarFile.toLowerCase().startsWith('live://')
              ? LiveRadarHome(uri: radarFile, config: config)
              : AnnotatedRadarViewport(filePath: radarFile, config: config),
        ),
      ),
    );
  }
}

/// Owns the [LiveRadarController] for a `live://` source.
class LiveRadarHome extends StatefulWidget {
  const LiveRadarHome({super.key, required this.uri, required this.config});

  final String uri;
  final ValueListenable<AnnotationConfig> config;

  @override
  State<LiveRadarHome> createState() => _LiveRadarHomeState();
}

class _LiveRadarHomeState extends State<LiveRadarHome> {
  LiveRadarController? _controller;
  Object? _error;

  @override
  void initState() {
    super.initState();
    try {
      _controller = LiveRadarController.live(widget.uri);
    } catch (error) {
      _error = error;
    }
  }

  @override
  void dispose() {
    _controller?.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final controller = _controller;
    if (controller == null) {
      return Center(
        child: Text('${widget.uri}: $_error', style: const TextStyle(color: Color(0xFFFF6E6E))),
      );
    }
    return LiveRadarViewport(controller: controller, config: widget.config);
  }
}
