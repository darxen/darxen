import 'package:material_ui/material_ui.dart';

import 'src/rust/api/animation.dart';
import 'src/rust/api/annotation.dart';
import 'src/rust/frb_generated.dart';
import 'widgets/live_radar.dart';
import 'widgets/radar_info_overlay.dart';
import 'widgets/radar_loop.dart';

/// Choose the product with `--dart-define=RADAR_FILE=...`:
/// * a Level III file path;
/// * `live://<site>[/<product>]` (e.g. `live://KTBW/N0Q`): the newest scans
///   from the NWS server, watched in the background and cached on disk so
///   restarts and offline runs reuse them (see `setRadarCacheDir`). The view
///   follows each new scan as it arrives;
/// * a directory of Level III files (e.g. `sample_data`): its most common
///   site and product, played as a loop;
/// * `mock://` (the default), a synthetic frame generated in Rust.
///
/// Loops play with Space, step with ←/→, change speed with `-`/`+` and
/// length with `[`/`]`.
const radarFile = String.fromEnvironment('RADAR_FILE', defaultValue: 'mock://');

/// Times in the overlay: `--dart-define=TIME_DISPLAY=both|utc|local`
/// (default both). The `T` key cycles them at run time and `L` toggles the
/// colour legend.
const timeDisplay = String.fromEnvironment(
  'TIME_DISPLAY',
  defaultValue: 'both',
);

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
        body: radarFile.toLowerCase().startsWith('live://')
            ? LiveRadarHome(uri: radarFile, config: config)
            : FileRadarHome(path: radarFile, config: config),
      ),
    );
  }
}

/// Owns the [LiveRadarController] for a `live://` source.
class LiveRadarHome extends StatefulWidget {
  const LiveRadarHome({super.key, required this.uri, required this.config});

  final String uri;
  final ValueNotifier<AnnotationConfig> config;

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
        child: Text(
          '${widget.uri}: $_error',
          style: const TextStyle(color: Color(0xFFFF6E6E)),
        ),
      );
    }
    return LiveRadarViewport(controller: controller, config: widget.config);
  }
}

/// A file, or a directory played as a loop: asks Rust to list [path] as a
/// directory first, and shows it as a single file if that fails.
class FileRadarHome extends StatefulWidget {
  const FileRadarHome({super.key, required this.path, required this.config});

  final String path;
  final ValueNotifier<AnnotationConfig> config;

  @override
  State<FileRadarHome> createState() => _FileRadarHomeState();
}

class _FileRadarHomeState extends State<FileRadarHome> {
  StaticLoopSource? _loop;
  bool _resolved = false;
  String? _error;

  int _generation = 0;

  @override
  void initState() {
    super.initState();
    _resolve();
  }

  @override
  void didUpdateWidget(FileRadarHome oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.path != widget.path) {
      _loop?.dispose();
      _loop = null;
      _resolved = false;
      _error = null;
      _resolve();
    }
  }

  void _resolve() {
    final generation = ++_generation;
    final path = widget.path;
    if (path.startsWith('mock://')) {
      _resolved = true;
      return;
    }
    bool stale() => !mounted || generation != _generation;
    listRadarFrames(dir: path).then(
      (dir) {
        if (stale()) return;
        setState(() {
          _resolved = true;
          if (dir.frames.isEmpty) {
            _error = '$path: no Level III files';
          } else {
            _loop = StaticLoopSource(dir.frames);
          }
        });
      },
      // Not a directory: a single file.
      onError: (Object _) {
        if (!stale()) setState(() => _resolved = true);
      },
    );
  }

  @override
  void dispose() {
    _loop?.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final loop = _loop;
    final error = _error;
    if (!_resolved) return const SizedBox.expand();
    if (error != null) {
      return Center(
        child: Text(error, style: const TextStyle(color: Color(0xFFFF6E6E))),
      );
    }
    if (loop != null) return RadarLoopView(source: loop, config: widget.config);
    return RadarInfoShortcuts(
      config: widget.config,
      child: AnnotatedRadarViewport(
        filePath: widget.path,
        config: widget.config,
      ),
    );
  }
}
