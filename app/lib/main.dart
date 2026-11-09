import 'package:material_ui/material_ui.dart';

import 'src/rust/frb_generated.dart';
import 'widgets/radar_viewport.dart';

/// Choose the product with `--dart-define=RADAR_FILE=/path/to/file`;
/// defaults to the synthetic frame generated in Rust.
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
