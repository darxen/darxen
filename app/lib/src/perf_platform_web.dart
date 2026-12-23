// The web has no environment, `/proc` or files: profiling there is switched
// on with `--dart-define=DARXEN_PROFILE=true`, and the trace is read from
// the page (`darxenPerfExport()` in the console, or the test driver).

import 'dart:js_interop';
import 'dart:js_interop_unsafe';

String? perfEnv(String name) => null;

int? perfRssBytes() => null;

int? perfMaxRssBytes() => null;

int? perfCpuMicros() => null;

int? perfThreadCount() => null;

Future<void> perfWriteFile(String path, String text) async =>
    throw UnsupportedError('no files on the web');

String? perfDefaultDir() => null;

Never perfExit() => throw UnsupportedError('no exit on the web');

/// `darxenPerfExport()` in the page returns the trace so far, as JSON.
void perfExpose(String Function() export) {
  globalContext['darxenPerfExport'] = (() => export().toJS).toJS;
}
