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

/// How many times as fast as real time the replay's clock runs: 1 without
/// a simulated clock, 0 while it is stopped.
double get replaySpeed => _speed;
double _speed = 1;

/// Sets the replay mode from the defines, in Rust (which fetches) and in
/// the app's [clock]. Call after `RustLib.init`, before anything fetches.
/// Nothing to do without them (and on the web, which has no replay yet).
void configureReplay({
  String archive = archiveDefine,
  String clockSpec = clockDefine,
}) {
  if (archive.isEmpty && clockSpec.isEmpty) return;
  if (kIsWeb)
    throw UnsupportedError('archive replay is not available on the web');
  final mode = rust.configureReplay(archive: archive, clock: clockSpec);
  _event = mode.event;
  final sim = mode.clock;
  if (sim != null) {
    _speed = sim.speed;
    setAppClock(
      simulatedClock(
        anchorMs: sim.anchorMs.toInt(),
        realAnchorMs: sim.realAnchorMs.toInt(),
        speed: sim.speed,
      ),
    );
  }
}
