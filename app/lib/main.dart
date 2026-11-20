import 'package:material_ui/material_ui.dart';

import 'src/rust/api/animation.dart';
import 'src/rust/api/annotation.dart';
import 'src/rust/frb_generated.dart';
import 'widgets/live_radar.dart';
import 'widgets/product_toolbar.dart';
import 'widgets/radar_info_overlay.dart';
import 'widgets/radar_loop.dart';
import 'widgets/radar_source_controller.dart';
import 'widgets/site_layer.dart';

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
/// length with `[`/`]`. Click a radar site on the map to switch to it (live);
/// `S` shows or hides the sites. Live sources get a product toolbar: `1`–`8`
/// pick a product, PageUp / PageDown the tilt, `` ` `` the previous product.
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
        body: RadarHome(source: radarFile, config: config),
      ),
    );
  }
}

/// The app's radar: whatever [source] names first, then any radar site
/// clicked on the map ([RadarSourceController]).
class RadarHome extends StatefulWidget {
  const RadarHome({
    super.key,
    required this.source,
    required this.config,
    this.open,
    this.uriForSite,
    this.catalog,
  });

  /// A `live://` URI, a Level III file or directory, or `mock://`.
  final String source;
  final ValueNotifier<AnnotationConfig> config;

  /// Opens live sources (tests pass fakes).
  final LiveControllerFactory? open;
  final SiteUriBuilder? uriForSite;
  final ProductCatalog? catalog;

  @override
  State<RadarHome> createState() => RadarHomeState();
}

class RadarHomeState extends State<RadarHome> {
  late final RadarSourceController sources = RadarSourceController(
    widget.source,
    open: widget.open,
    uriForSite: widget.uriForSite,
    catalog: widget.catalog,
  );

  @override
  void dispose() {
    sources.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return SitePickerScope(
      picker: sources,
      child: ListenableBuilder(
        listenable: sources,
        builder: (context, _) {
          final active = sources.active;
          if (active != null) {
            // One viewport across site and product switches: its view, and
            // the old picture until the new one is ready, carry over.
            return ProductShortcuts(
              controller: sources,
              child: Column(
                children: [
                  ProductToolbar(controller: sources),
                  Expanded(
                    child: LiveRadarViewport(
                      key: const ValueKey('live'),
                      controller: active,
                      config: widget.config,
                      sourceController: sources,
                    ),
                  ),
                ],
              ),
            );
          }
          final path = sources.filePath;
          if (path != null) {
            return FileRadarHome(
              path: path,
              config: widget.config,
              status: (child) => SwitchStatusLine(controller: sources, child: child),
            );
          }
          return Center(
            child: Text(
              '${sources.activeUri}: ${sources.error}',
              style: const TextStyle(color: Color(0xFFFF6E6E)),
            ),
          );
        },
      ),
    );
  }
}

/// A file, or a directory played as a loop: asks Rust to list [path] as a
/// directory first, and shows it as a single file if that fails.
class FileRadarHome extends StatefulWidget {
  const FileRadarHome({super.key, required this.path, required this.config, this.status});

  final String path;
  final ValueNotifier<AnnotationConfig> config;

  /// Wraps the bottom-right block (the site-switch status line).
  final Widget Function(Widget child)? status;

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
    final status = widget.status ?? (child) => child;
    if (loop != null) {
      return RadarLoopView(
        source: loop,
        config: widget.config,
        bottomRight: (player) => status(LoopStatusLine(player: player)),
      );
    }
    return RadarInfoShortcuts(
      config: widget.config,
      child: AnnotatedRadarViewport(
        filePath: widget.path,
        config: widget.config,
        bottomRight: status(const SizedBox.shrink()),
      ),
    );
  }
}
