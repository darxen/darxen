import 'dart:convert';
import 'dart:io';

import 'package:integration_test/integration_test_driver.dart';

/// The host side of `integration_test/screenshots_test.dart` on Android
/// (`tools/screenshots.py --views android`): writes the pictures the test
/// reported, base64 PNGs keyed by their output path on the host.
Future<void> main() => integrationDriver(
  responseDataCallback: (data) async {
    final pictures = (data?['screenshots'] as Map?) ?? const {};
    for (final MapEntry(:key, :value) in pictures.entries) {
      File(key as String)
        ..createSync(recursive: true)
        ..writeAsBytesSync(base64Decode(value as String));
      stdout.writeln('wrote $key');
    }
  },
);
