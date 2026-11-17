import 'package:material_ui/material_ui.dart';

import 'src/rust/frb_generated.dart';
import 'widgets/radar_viewport.dart';

/// Choose the product with `--dart-define=RADAR_FILE=...`:
/// * a Level III file path;
/// * `live://<site>[/<product>]` (e.g. `live://KTBW/P94R0`) for the newest
///   scan from the NWS server, cached on disk so restarts and offline runs
///   reuse it (see `setRadarCacheDir`);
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
    return const MaterialApp(
      title: 'Darxen',
      home: Scaffold(
        backgroundColor: Color(0xFF101418),
        body: RadarViewport(filePath: radarFile),
      ),
    );
  }
}
