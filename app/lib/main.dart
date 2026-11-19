import 'package:material_ui/material_ui.dart';

import 'src/rust/frb_generated.dart';
import 'widgets/live_radar.dart';
import 'widgets/radar_viewport.dart';

/// Choose the product with `--dart-define=RADAR_FILE=...`:
/// * a Level III file path;
/// * `live://<site>[/<product>]` (e.g. `live://KTBW/N0Q`): the newest scans
///   from the NWS server, watched in the background and cached on disk so
///   restarts and offline runs reuse them (see `setRadarCacheDir`). The view
///   follows each new scan as it arrives;
/// * `mock://` (the default), a synthetic frame generated in Rust.
const radarFile = String.fromEnvironment('RADAR_FILE', defaultValue: 'mock://');

Future<void> main() async {
  await RustLib.init();
  runApp(const DarxenApp());
}

class DarxenApp extends StatelessWidget {
  const DarxenApp({super.key});

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: 'Darxen',
      home: Scaffold(
        backgroundColor: const Color(0xFF101418),
        body: radarFile.toLowerCase().startsWith('live://')
            ? const LiveRadarHome(uri: radarFile)
            : const RadarViewport(filePath: radarFile),
      ),
    );
  }
}

/// Owns the [LiveRadarController] for a `live://` source.
class LiveRadarHome extends StatefulWidget {
  const LiveRadarHome({super.key, required this.uri});

  final String uri;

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
    return LiveRadarViewport(controller: controller);
  }
}
