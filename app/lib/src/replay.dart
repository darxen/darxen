import 'package:flutter/foundation.dart';

import 'clock.dart';
import 'rust/api/replay.dart' as rust;

/// `--dart-define=DARXEN_ARCHIVE=<root>/<slug>`: replay an archived event
/// (fetched by `darxen-archive`) as if it were live. Desktop and Android.
const archiveDefine = String.fromEnvironment('DARXEN_ARCHIVE');

/// `--dart-define=DARXEN_CLOCK=<RFC 3339>[@<speed>x]`: the simulated now
/// (default: the event's focus, stopped).
const clockDefine = String.fromEnvironment('DARXEN_CLOCK');

/// The event being replayed; `null` for live data.
rust.ReplayInfo? get replayEvent => _event;
rust.ReplayInfo? _event;

/// The info box's tag: `Archive · Hurricane Ian landfall`, so replayed data
/// can't pass for live.
String? get archiveTag {
  final event = _event;
  if (event == null) return null;
  return 'Archive · ${event.title.isEmpty ? event.slug : event.title}';
}

/// Sets the replay mode from the defines, in Rust (which fetches) and in
/// the app's [clock]. Call after `RustLib.init`, before anything fetches.
/// Nothing to do without them (and on the web, which has no replay yet).
void configureReplay({String archive = archiveDefine, String clockSpec = clockDefine}) {
  if (archive.isEmpty && clockSpec.isEmpty) return;
  if (kIsWeb) throw UnsupportedError('archive replay is not available on the web');
  final mode = rust.configureReplay(archive: archive, clock: clockSpec);
  _event = mode.event;
  final sim = mode.clock;
  if (sim != null) {
    setAppClock(
      simulatedClock(anchorMs: sim.anchorMs.toInt(), realAnchorMs: sim.realAnchorMs.toInt(), speed: sim.speed),
    );
  }
}

/// For tests: a replayed event without Rust.
@visibleForTesting
set replayEventForTest(rust.ReplayInfo? event) => _event = event;
