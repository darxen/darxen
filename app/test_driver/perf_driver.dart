import 'dart:convert';
import 'dart:io';

import 'package:integration_test/integration_test_driver.dart';

/// The host side of `integration_test/perf_scenarios_test.dart`
/// (`tools/perf.sh`): writes what the test reported to `PERF_DRIVER_OUT`
/// (default `build/perf/latest.json`). Natively that is the summary (the
/// app wrote the whole trace itself); on the web, the whole trace.
Future<void> main() => integrationDriver(
  responseDataCallback: (data) async {
    final path =
        Platform.environment['PERF_DRIVER_OUT'] ?? 'build/perf/latest.json';
    File(path)
      ..createSync(recursive: true)
      ..writeAsStringSync(jsonEncode(data));
    stdout.writeln('perf: wrote $path');
  },
);
