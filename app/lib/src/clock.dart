import 'package:clock/clock.dart' as pkg;

export 'package:clock/clock.dart' show Clock, withClock;

/// The app's clock, for every read of "now" that decides what data is
/// current: scan ages and "No recent scans", "N min ago", the loop bar,
/// warnings, site status and the car display.
///
/// Normally the system clock. In an archive replay ([setAppClock], from
/// `DARXEN_CLOCK` or the event's focus) a simulated one, stopped or running
/// faster than real time. A zone's clock ([withClock], as tests use) wins
/// over both, so this is a drop-in for `package:clock`'s `clock`.
pkg.Clock get clock {
  final zoned = pkg.clock;
  // `package:clock` falls back to this constant when no zone sets one.
  return identical(zoned, const pkg.Clock()) ? _app : zoned;
}

pkg.Clock _app = const pkg.Clock();

/// Replaces the app's clock (see [clock]).
void setAppClock(pkg.Clock clock) => _app = clock;

/// A clock reading [anchorMs] at the real time [realAnchorMs] and advancing
/// [speed] times as fast (0: stopped).
pkg.Clock simulatedClock({
  required int anchorMs,
  required int realAnchorMs,
  required double speed,
}) => pkg.Clock(
  () => DateTime.fromMillisecondsSinceEpoch(
    anchorMs +
        ((DateTime.now().millisecondsSinceEpoch - realAnchorMs) * speed)
            .round(),
  ),
);
