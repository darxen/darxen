import 'package:material_ui/material_ui.dart';

import 'src/rust/frb_generated.dart';
import 'widgets/overlay_painter.dart';
import 'widgets/radar_viewport.dart';

/// Choose the product with `--dart-define=RADAR_FILE=/path/to/file`;
/// defaults to the synthetic frame generated in Rust.
const radarFile = String.fromEnvironment('RADAR_FILE', defaultValue: 'mock://');

/// Drawn bottom to top. Colours follow the legacy Darxen styling.
const mapOverlays = [
  OverlayStyle(
    asset: 'assets/shapefiles/counties.shp',
    color: Color(0x7FB3B3B3),
    strokeWidth: 0.75,
  ),
  OverlayStyle(
    asset: 'assets/shapefiles/states.shp',
    color: Color(0xCCFFFFFF),
    strokeWidth: 1.5,
  ),
];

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
        body: RadarViewport(filePath: radarFile, overlays: mapOverlays),
      ),
    );
  }
}
