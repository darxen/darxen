import 'dart:math' as math;

import 'package:flutter/foundation.dart';
import 'package:flutter/gestures.dart';
import 'package:material_ui/material_ui.dart';

import '../src/rust/api/annotation.dart';
import '../src/rust/api/live.dart';
import 'live_radar.dart';
import 'radar_info_overlay.dart';
import 'radar_loop.dart';
import 'selected_builder.dart';

const kLoopBarHeight = 56.0;
const kLoopBarColor = Color(0xFF181C20);
const kLoopBarDivider = Color(0xFF2A3038);

/// A bar docked at the [top] or bottom of the window (the product toolbar,
/// the loop bar): paints [color] under the system bar on that edge and
/// under any side insets (a landscape cutout, 3-button navigation), and
/// keeps [child] clear of them all (`MediaQuery.paddingOf`).
class SystemBarBackdrop extends StatelessWidget {
  const SystemBarBackdrop({
    super.key,
    required this.top,
    this.color = kLoopBarColor,
    required this.child,
  });

  final bool top;
  final Color color;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    final bars = MediaQuery.paddingOf(context);
    return ColoredBox(
      color: color,
      child: Padding(
        padding: EdgeInsets.only(
          left: bars.left,
          right: bars.right,
          top: top ? bars.top : 0,
          bottom: top ? 0 : bars.bottom,
        ),
        child: child,
      ),
    );
  }
}

/// Below this width the bar keeps play/pause and the timeline, and moves
/// the rest into an overflow menu. The full bar's buttons, end labels and
/// menus take about 590 dp, so this leaves its timeline at least 170.
const kLoopBarCompactWidth = 760.0;

const _iconColor = Color(0xFFD0D4D8);
const _disabledColor = Color(0xFF4A5058);
const _labelStyle = TextStyle(
  fontFamily: 'NotoSansMono',
  fontSize: 10.5,
  color: Color(0xFFB0B6BC),
  // Also readable outside a `Material` (the car display).
  decoration: TextDecoration.none,
);
const _menuLabelStyle = TextStyle(
  fontFamily: 'NotoSansMono',
  fontSize: 12,
  color: _iconColor,
  // Also readable outside a `Material` (the car display).
  decoration: TextDecoration.none,
);

/// Frame counts the menu offers.
const loopFrameCounts = [6, 12, 24, 36, 48, 60];

/// The UTC offset in hours (and minutes), as `darxen_core::annotation`
/// writes it when the zone has no abbreviation: `UTC−5`, `UTC+5:30`.
String _zoneName(int offsetSeconds, String abbrev) {
  if (abbrev.isNotEmpty) return abbrev;
  final minutes = offsetSeconds ~/ 60;
  final sign = minutes < 0 ? '−' : '+';
  final (h, m) = (minutes.abs() ~/ 60, minutes.abs() % 60);
  if (h == 0 && m == 0) return 'UTC';
  return m == 0 ? 'UTC$sign$h' : 'UTC$sign$h:${m.toString().padLeft(2, '0')}';
}

String _two(int n) => n.toString().padLeft(2, '0');

/// The instant at [epochSeconds] in the zone [zoneAt] gives, as wall-clock
/// fields (a UTC `DateTime` shifted by the offset), with the zone's name.
(DateTime, String) _local(int epochSeconds, LocalZoneAt zoneAt) {
  final (offset, abbrev) = zoneAt(epochSeconds);
  final wall = DateTime.fromMillisecondsSinceEpoch(
    (epochSeconds + offset) * 1000,
    isUtc: true,
  );
  return (wall, _zoneName(offset, abbrev));
}

String _twelveHour(DateTime t, {required bool seconds}) {
  final hour = t.hour % 12 == 0 ? 12 : t.hour % 12;
  final secs = seconds ? ':${_two(t.second)}' : '';
  return '$hour:${_two(t.minute)}$secs ${t.hour < 12 ? 'AM' : 'PM'}';
}

/// A scan time in the overlay's format, as the `VT` line shows it
/// (`darxen_core::annotation`): `19:17:42Z`, `2:17:42 PM EST`, or both.
String formatScanTime(
  int epochSeconds,
  TimeDisplay display, {
  LocalZoneAt zoneAt = systemZoneAt,
}) {
  final utc = DateTime.fromMillisecondsSinceEpoch(
    epochSeconds * 1000,
    isUtc: true,
  );
  final z = '${_two(utc.hour)}:${_two(utc.minute)}:${_two(utc.second)}Z';
  if (display == TimeDisplay.utc) return z;
  final (wall, zone) = _local(epochSeconds, zoneAt);
  final local = '${_twelveHour(wall, seconds: true)} $zone';
  return display == TimeDisplay.local ? local : '$z  $local';
}

/// A short scan time for the timeline's ends: `19:17Z` or `2:17 PM` (both
/// shows UTC: there is no room for two).
String formatScanClock(
  int epochSeconds,
  TimeDisplay display, {
  LocalZoneAt zoneAt = systemZoneAt,
}) {
  if (display != TimeDisplay.local) {
    final utc = DateTime.fromMillisecondsSinceEpoch(
      epochSeconds * 1000,
      isUtc: true,
    );
    return '${_two(utc.hour)}:${_two(utc.minute)}Z';
  }
  return _twelveHour(_local(epochSeconds, zoneAt).$1, seconds: false);
}

/// `58 min`, or `3 h 05 min` from two hours up.
String formatSpan(int seconds) {
  final minutes = (seconds / 60).round();
  if (minutes < 120) return '$minutes min';
  return '${minutes ~/ 60} h ${_two(minutes % 60)} min';
}

/// The loop's controls, docked under the map: transport, a [LoopTimeline]
/// with trim handles, speed, frame count and (live sources) a [LiveBadge].
///
/// Takes no space while the window has fewer than 2 frames. Below
/// [kLoopBarCompactWidth] it keeps play/pause and the timeline and moves the
/// rest into an overflow menu.
class LoopControlBar extends StatelessWidget {
  const LoopControlBar({
    super.key,
    required this.player,
    required this.config,
    this.zoneAt = systemZoneAt,
    this.enabled = true,
  });

  final RadarLoopPlayer player;
  final ValueListenable<AnnotationConfig> config;
  final LocalZoneAt zoneAt;

  /// `false` while the radar is cleared: an empty timeline, and stepping
  /// and play disabled (speed and frame count stay).
  final bool enabled;

  @override
  Widget build(BuildContext context) {
    // A step of a playing loop changes only the timeline, which listens for
    // itself.
    return SelectedBuilder(
      listenable: player,
      select: () => (
        player.frames,
        player.index <= 0,
        player.index >= player.length - 1,
        player.playing,
        player.buffering,
        player.speed,
        player.frameCount,
        LiveBadge.isLive(player),
        switch (player.source) {
          final LiveRadarController live => live.lastUpdate,
          _ => null,
        },
      ),
      builder: (context) {
        // Always docked, so the map never changes size: controls that can do
        // nothing right now (a single frame, or already at an end) are
        // disabled instead.
        final n = enabled ? player.length : 0;
        final atStart = n < 2 || player.index <= 0;
        final atEnd = n < 2 || player.index >= n - 1;
        // Its own Material: the buttons' ink needs one wherever it is docked.
        // Under the navigation bar, the bar's colour continues.
        return SystemBarBackdrop(
          top: false,
          child: Material(
            color: kLoopBarColor,
            shape: const Border(top: BorderSide(color: kLoopBarDivider)),
            child: SizedBox(
              height: kLoopBarHeight,
              child: LayoutBuilder(
                builder: (context, constraints) {
                  final compact = constraints.maxWidth < kLoopBarCompactWidth;
                  final timeline = Expanded(
                    child: n < 2
                        ? const _EmptyTrack()
                        : LoopTimeline(
                            player: player,
                            config: config,
                            zoneAt: zoneAt,
                            showLabels: !compact,
                          ),
                  );
                  if (compact) {
                    return Row(
                      children: [
                        _PlayButton(player: player, enabled: enabled),
                        timeline,
                        _OverflowMenu(player: player, enabled: enabled),
                      ],
                    );
                  }
                  return Row(
                    children: [
                      _button(
                        Icons.first_page,
                        'Oldest (Home)',
                        atStart ? null : player.first,
                      ),
                      _button(
                        Icons.chevron_left,
                        'Step back (←)',
                        atStart ? null : () => player.step(-1),
                      ),
                      _PlayButton(player: player, enabled: enabled),
                      _button(
                        Icons.chevron_right,
                        'Step forward (→)',
                        atEnd ? null : () => player.step(1),
                      ),
                      _button(
                        Icons.last_page,
                        'Newest (End)',
                        atEnd ? null : player.last,
                      ),
                      const SizedBox(width: 8),
                      timeline,
                      const SizedBox(width: 8),
                      SpeedMenu(player: player),
                      FrameCountMenu(player: player),
                      if (player.source.isLive) LiveBadge(player: player),
                      const SizedBox(width: 8),
                    ],
                  );
                },
              ),
            ),
          ),
        );
      },
    );
  }

  /// `onPressed: null` disables it (dimmed).
  static Widget _button(
    IconData icon,
    String tooltip,
    VoidCallback? onPressed,
  ) => IconButton(
    icon: Icon(icon, color: onPressed == null ? _disabledColor : _iconColor),
    tooltip: tooltip,
    onPressed: onPressed,
  );
}

/// The timeline's place while there is nothing to scrub (fewer than two
/// frames): the bare track, so the bar keeps its layout.
class _EmptyTrack extends StatelessWidget {
  const _EmptyTrack();

  @override
  Widget build(BuildContext context) {
    return const Padding(
      key: Key('emptyTrack'),
      padding: EdgeInsets.symmetric(
        horizontal: LoopTimeline.handleHitWidth / 2,
      ),
      child: Center(
        child: SizedBox(
          height: 4,
          width: double.infinity,
          child: ColoredBox(color: Color(0xFF2A3038)),
        ),
      ),
    );
  }
}

class _PlayButton extends StatelessWidget {
  const _PlayButton({required this.player, required this.enabled});

  final RadarLoopPlayer player;
  final bool enabled;

  @override
  Widget build(BuildContext context) {
    final playing = player.playing;
    final can = enabled && (playing || player.length >= 2);
    return Stack(
      alignment: Alignment.center,
      children: [
        IconButton(
          icon: Icon(
            playing ? Icons.pause : Icons.play_arrow,
            color: can ? _iconColor : _disabledColor,
          ),
          tooltip: playing ? 'Pause (Space)' : 'Play (Space)',
          // Nothing to play with a single frame.
          onPressed: can ? player.togglePlay : null,
        ),
        if (player.buffering)
          const Positioned(
            right: 8,
            top: 8,
            child: SizedBox.square(
              key: Key('buffering'),
              dimension: 10,
              child: CircularProgressIndicator(
                strokeWidth: 1.5,
                color: _iconColor,
              ),
            ),
          ),
      ],
    );
  }
}

/// `1×`: a menu of [RadarLoopPlayer.speeds].
class SpeedMenu extends StatelessWidget {
  const SpeedMenu({super.key, required this.player});

  final RadarLoopPlayer player;

  @override
  Widget build(BuildContext context) {
    return PopupMenuButton<double>(
      tooltip: 'Speed (- / +)',
      initialValue: player.speed,
      onSelected: player.setSpeed,
      itemBuilder: (context) => [
        for (final speed in RadarLoopPlayer.speeds)
          PopupMenuItem(value: speed, child: Text(speedLabel(speed))),
      ],
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 16),
        child: Text(speedLabel(player.speed), style: _menuLabelStyle),
      ),
    );
  }
}

/// `12 frames · 58 min`: a menu of [loopFrameCounts]; counts the source
/// cannot supply are disabled.
class FrameCountMenu extends StatelessWidget {
  const FrameCountMenu({super.key, required this.player});

  final RadarLoopPlayer player;

  @override
  Widget build(BuildContext context) {
    final frames = player.frames;
    final span = frames.isEmpty
        ? 0
        : frames.last.scanTimeEpoch.toInt() -
              frames.first.scanTimeEpoch.toInt();
    final max = player.source.maxFrameCount;
    return PopupMenuButton<int>(
      tooltip: 'Frames ([ / ])',
      initialValue: player.frameCount,
      onSelected: player.setFrameCount,
      itemBuilder: (context) => [
        for (final count in loopFrameCounts)
          PopupMenuItem(
            value: count,
            enabled: count <= max,
            child: Text('$count frames'),
          ),
      ],
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 16),
        child: Text(
          '${frames.length} frames · ${formatSpan(span)}',
          style: _menuLabelStyle,
        ),
      ),
    );
  }
}

/// `LIVE`: red while showing the newest scan and following new ones (not
/// playing, trim end open), grey otherwise. Tapping returns to that state.
/// Its tooltip says when the server is being reached over FTP because
/// HTTPS is unavailable.
class LiveBadge extends StatelessWidget {
  const LiveBadge({super.key, required this.player});

  final RadarLoopPlayer player;

  static const liveColor = Color(0xFFE53935);
  static const idleColor = Color(0xFF6A7178);

  /// Whether the view is following the newest scan.
  static bool isLive(RadarLoopPlayer player) =>
      !player.playing &&
      player.trimEnd == null &&
      player.index == player.length - 1;

  @override
  Widget build(BuildContext context) {
    final live = isLive(player);
    final source = player.source;
    final update = source is LiveRadarController ? source.lastUpdate : null;
    final via = update != null && update.transportFallback
        ? '\nvia ${update.transport} (HTTPS unavailable)'
        : '';
    return Tooltip(
      message: 'Show the newest scan and follow new ones$via',
      child: InkWell(
        onTap: player.goLive,
        borderRadius: BorderRadius.circular(4),
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 14),
          child: DecoratedBox(
            decoration: BoxDecoration(
              border: Border.all(color: live ? liveColor : idleColor),
              borderRadius: BorderRadius.circular(3),
            ),
            child: Padding(
              padding: const EdgeInsets.symmetric(horizontal: 5, vertical: 2),
              child: Text(
                'LIVE',
                style: TextStyle(
                  fontSize: 11,
                  fontWeight: FontWeight.w700,
                  color: live ? liveColor : idleColor,
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }
}

/// The compact layout's `⋯` menu: stepping, speed, frame count and clearing
/// the trim.
class _OverflowMenu extends StatelessWidget {
  const _OverflowMenu({required this.player, required this.enabled});

  final RadarLoopPlayer player;
  final bool enabled;

  @override
  Widget build(BuildContext context) {
    final max = player.source.maxFrameCount;
    return PopupMenuButton<VoidCallback>(
      tooltip: 'More',
      icon: const Icon(Icons.more_horiz, color: _iconColor),
      onSelected: (action) => action(),
      itemBuilder: (context) => [
        PopupMenuItem(
          value: () => player.step(-1),
          enabled: enabled && player.length >= 2 && player.index > 0,
          child: const Text('Step back'),
        ),
        PopupMenuItem(
          value: () => player.step(1),
          enabled:
              enabled && player.length >= 2 && player.index < player.length - 1,
          child: const Text('Step forward'),
        ),
        const PopupMenuDivider(),
        for (final speed in RadarLoopPlayer.speeds)
          CheckedPopupMenuItem(
            value: () => player.setSpeed(speed),
            checked: speed == player.speed,
            child: Text('Speed ${speedLabel(speed)}'),
          ),
        const PopupMenuDivider(),
        for (final count in loopFrameCounts)
          CheckedPopupMenuItem(
            value: () => player.setFrameCount(count),
            enabled: count <= max,
            checked: count == player.frameCount,
            child: Text('$count frames'),
          ),
        const PopupMenuDivider(),
        PopupMenuItem(
          value: player.clearTrim,
          enabled: player.isTrimmed,
          child: const Text('Clear trim'),
        ),
      ],
    );
  }
}

/// One slot per frame, oldest on the left: tap or drag to scrub (pauses),
/// drag the `[` and `]` handles to trim the played range (double-tap one to
/// open it), hover for the scan time. A SAILS repeat has a dot under its
/// slot, which explains the uneven spacing of a severe-weather loop.
class LoopTimeline extends StatefulWidget {
  const LoopTimeline({
    super.key,
    required this.player,
    required this.config,
    this.zoneAt = systemZoneAt,
    this.showLabels = true,
  });

  final RadarLoopPlayer player;
  final ValueListenable<AnnotationConfig> config;
  final LocalZoneAt zoneAt;

  /// The oldest and newest scan times at the ends (off in the compact bar,
  /// which needs the room for the track).
  final bool showLabels;

  /// Width of a handle's hit area, centred on the range edge.
  static const handleHitWidth = 24.0;

  /// Height of a handle's hit area.
  static const handleHitHeight = 40.0;

  /// The track (slots, playhead), for tests and hit geometry.
  static const trackKey = Key('loopTrack');

  /// Narrowest track the compact layout keeps.
  static const minTrackWidth = 160.0;

  @override
  State<LoopTimeline> createState() => _LoopTimelineState();
}

class _LoopTimelineState extends State<LoopTimeline>
    with SingleTickerProviderStateMixin {
  final _trackKey = GlobalKey();
  late final AnimationController _pulse = AnimationController(
    vsync: this,
    duration: const Duration(milliseconds: 900),
  );
  int? _hovered;

  RadarLoopPlayer get player => widget.player;

  @override
  void dispose() {
    _pulse.dispose();
    super.dispose();
  }

  /// Pulse only while some slot is loading.
  void _syncPulse() {
    final loading = [
      for (var i = 0; i < player.length; i++) player.frameState(i),
    ].contains(FrameLoadState.loading);
    if (loading && !_pulse.isAnimating) {
      _pulse.repeat(reverse: true);
    } else if (!loading && _pulse.isAnimating) {
      _pulse.stop();
    }
  }

  /// Slot under track-local [x].
  int _slotAt(double x, double width) =>
      (x / width * player.length).floor().clamp(0, player.length - 1);

  double _trackX(Offset global) {
    final box = _trackKey.currentContext!.findRenderObject()! as RenderBox;
    return box.globalToLocal(global).dx;
  }

  void _scrub(PointerEvent event, double width) {
    final mouse = event.kind == PointerDeviceKind.mouse;
    if (mouse && event.buttons & kPrimaryButton == 0) return;
    player.seek(_slotAt(event.localPosition.dx, width));
  }

  @override
  Widget build(BuildContext context) {
    return ValueListenableBuilder<AnnotationConfig>(
      valueListenable: widget.config,
      builder: (context, config, _) => SelectedBuilder(
        listenable: player,
        select: () => (
          player.frames,
          player.rangeStartIndex,
          player.rangeEndIndex,
          player.trimStart,
          player.trimEnd,
          switch (_hovered) {
            final i? when i < player.length => player.frameState(i),
            _ => null,
          },
        ),
        builder: (context) {
          final frames = player.frames;
          final display = config.time;
          String clock(int i) => formatScanClock(
            frames[i].scanTimeEpoch.toInt(),
            display,
            zoneAt: widget.zoneAt,
          );
          return Row(
            children: [
              if (widget.showLabels) Text(clock(0), style: _labelStyle),
              Expanded(
                child: ConstrainedBox(
                  constraints: const BoxConstraints(
                    minWidth: LoopTimeline.minTrackWidth,
                  ),
                  child: LayoutBuilder(
                    builder: (context, constraints) =>
                        _track(constraints.maxWidth, config, clock),
                  ),
                ),
              ),
              if (widget.showLabels)
                Text(clock(frames.length - 1), style: _labelStyle),
            ],
          );
        },
      ),
    );
  }

  /// The slots are inset by half a handle on each side, so the handles at
  /// the ends stay inside the track's hit area.
  static const _inset = LoopTimeline.handleHitWidth / 2;

  Widget _track(
    double outer,
    AnnotationConfig config,
    String Function(int) clock,
  ) {
    final display = config.time;
    final n = player.length;
    final width = outer - 2 * _inset;
    final slot = width / n;
    final startX = player.rangeStartIndex * slot;
    final endX = (player.rangeEndIndex + 1) * slot;
    final hovered = _hovered;
    String frameValue(int i) {
      final at = i.clamp(0, n - 1);
      return 'frame ${at + 1} of $n, ${clock(at)}';
    }

    return Stack(
      clipBehavior: Clip.none,
      children: [
        Positioned(
          left: _inset,
          right: _inset,
          top: 0,
          bottom: 0,
          child: MouseRegion(
            key: _trackKey,
            onHover: (e) =>
                setState(() => _hovered = _slotAt(e.localPosition.dx, width)),
            onExit: (_) => setState(() => _hovered = null),
            child: Listener(
              behavior: HitTestBehavior.opaque,
              onPointerDown: (e) => _scrub(e, width),
              onPointerMove: (e) => _scrub(e, width),
              child: ListenableBuilder(
                listenable: player,
                builder: (context, _) {
                  _syncPulse();
                  return Semantics(
                    slider: true,
                    label: 'Loop frame',
                    value: frameValue(player.index),
                    increasedValue: frameValue(player.index + 1),
                    decreasedValue: frameValue(player.index - 1),
                    onIncrease: () => player.step(1),
                    onDecrease: () => player.step(-1),
                    // Its own layer, or a step would paint the bar and the
                    // toolbar again too.
                    child: RepaintBoundary(
                      child: CustomPaint(
                        key: LoopTimeline.trackKey,
                        painter: _TimelinePainter(
                          player: player,
                          pulse: _pulse,
                          showSails: config.showSails,
                        ),
                      ),
                    ),
                  );
                },
              ),
            ),
          ),
        ),
        _handle(
          key: const Key('trimStart'),
          x: startX,
          pinned: player.trimStart != null,
          start: true,
          onDrag: (x) =>
              player.setTrimStart((x / slot).round().clamp(0, n - 1)),
          onOpen: () => player.setTrimStart(null),
        ),
        _handle(
          key: const Key('trimEnd'),
          x: endX,
          pinned: player.trimEnd != null,
          start: false,
          onDrag: (x) =>
              player.setTrimEnd(((x / slot).round() - 1).clamp(0, n - 1)),
          onOpen: () => player.setTrimEnd(null),
        ),
        if (hovered != null && hovered < n)
          Positioned(
            left: (_inset + (hovered + 0.5) * slot - 90).clamp(
              -60.0,
              math.max(-60.0, width - 120),
            ),
            bottom: kLoopBarHeight - 4,
            child: IgnorePointer(
              child: InfoBlock(
                key: const Key('hoverTime'),
                lines: [
                  [
                    [
                      if (config.showSails)
                        ?sailsCutLabel(player.frames[hovered]),
                      formatScanTime(
                        player.frames[hovered].scanTimeEpoch.toInt(),
                        display,
                        zoneAt: widget.zoneAt,
                      ),
                    ].join(' · '),
                    if (player.frameState(hovered) != FrameLoadState.ready)
                      'loading…',
                  ].join('  '),
                ],
              ),
            ),
          ),
      ],
    );
  }

  Widget _handle({
    required Key key,
    required double x,
    required bool pinned,
    required bool start,
    required ValueChanged<double> onDrag,
    required VoidCallback onOpen,
  }) {
    return Positioned(
      left: _inset + x - LoopTimeline.handleHitWidth / 2,
      top: (kLoopBarHeight - 1 - LoopTimeline.handleHitHeight) / 2,
      width: LoopTimeline.handleHitWidth,
      height: LoopTimeline.handleHitHeight,
      child: GestureDetector(
        key: key,
        behavior: HitTestBehavior.opaque,
        onHorizontalDragUpdate: (d) => onDrag(_trackX(d.globalPosition)),
        onDoubleTap: onOpen,
        child: CustomPaint(
          painter: _HandlePainter(pinned: pinned, start: start),
        ),
      ),
    );
  }
}

/// Track vertical centre within the bar.
const _trackY = 31.0;

/// `SAILS cut`, `SAILS 2 cut` for a supplemental cut; `null` otherwise.
String? sailsCutLabel(LiveFrameInfo frame) =>
    switch ((frame.cut, frame.sailsIndex)) {
      (FrameCut.supplemental, <= 1) => 'SAILS cut',
      (FrameCut.supplemental, final i) => 'SAILS $i cut',
      _ => null,
    };

class _TimelinePainter extends CustomPainter {
  _TimelinePainter({
    required this.player,
    required this.pulse,
    required this.showSails,
  }) : super(repaint: Listenable.merge([player, pulse]));

  final RadarLoopPlayer player;
  final Animation<double> pulse;

  /// Dots under SAILS slots ([AnnotationConfig.showSails]).
  final bool showSails;

  static const ready = Color(0xFF8A9199);
  static const loading = Color(0xFF3A4048);
  static const loadingPulse = Color(0xFF5A626B);
  static const knob = Color(0xFFFFFFFF);

  /// Diameter of the dot under a SAILS slot.
  static const sailsDot = 3.0;

  /// Its centre, below the track centre.
  static const sailsDotY = _trackY + 6;

  @override
  void paint(Canvas canvas, Size size) {
    final n = player.length;
    if (n == 0) return;
    final slot = size.width / n;
    final gap = slot > 4 ? 1.0 : 0.0;
    final start = player.rangeStartIndex;
    final end = player.rangeEndIndex;
    final paint = Paint();
    for (var i = 0; i < n; i++) {
      var color = switch (player.frameState(i)) {
        FrameLoadState.ready => ready,
        FrameLoadState.loading => Color.lerp(
          loading,
          loadingPulse,
          pulse.value,
        )!,
        FrameLoadState.failed => kInfoErrorColor,
      };
      if (i < start || i > end) color = color.withValues(alpha: color.a * 0.35);
      paint.color = color;
      canvas.drawRect(
        Rect.fromLTRB(
          i * slot + gap,
          _trackY - 2,
          (i + 1) * slot - gap,
          _trackY + 2,
        ),
        paint,
      );
      if (showSails && player.frames[i].cut == FrameCut.supplemental) {
        canvas.drawCircle(
          Offset((i + 0.5) * slot, sailsDotY),
          sailsDot / 2,
          paint,
        );
      }
    }

    // Breaks in coverage: gaps over twice the median.
    final times = [for (final f in player.frames) f.scanTimeEpoch.toInt()];
    final gaps = [for (var i = 1; i < n; i++) times[i] - times[i - 1]];
    if (gaps.isNotEmpty) {
      final median = ([...gaps]..sort())[gaps.length ~/ 2];
      for (var i = 0; i < gaps.length; i++) {
        if (median > 0 && gaps[i] > 2 * median) {
          final mark = TextPainter(
            text: const TextSpan(
              text: '≈',
              style: TextStyle(fontSize: 11, color: Color(0xFFFFC107)),
            ),
            textDirection: TextDirection.ltr,
          )..layout();
          mark.paint(
            canvas,
            Offset((i + 1) * slot - mark.width / 2, _trackY + 3),
          );
        }
      }
    }

    paint.color = knob;
    canvas.drawCircle(
      Offset((player.index + 0.5) * slot, _trackY - 10),
      6,
      paint,
    );
  }

  @override
  bool shouldRepaint(_TimelinePainter old) => true;
}

class _HandlePainter extends CustomPainter {
  _HandlePainter({required this.pinned, required this.start});

  final bool pinned;
  final bool start;

  @override
  void paint(Canvas canvas, Size size) {
    final paint = Paint()
      ..color = pinned ? const Color(0xFFFFC107) : const Color(0xFF6A7178)
      ..strokeWidth = 2
      ..style = PaintingStyle.stroke;
    final cx = size.width / 2;
    final top = _trackY - 8 - (kLoopBarHeight - 1 - size.height) / 2;
    final bottom = top + 16;
    final arm = start ? 4.0 : -4.0;
    canvas.drawPath(
      Path()
        ..moveTo(cx + arm, top)
        ..lineTo(cx, top)
        ..lineTo(cx, bottom)
        ..lineTo(cx + arm, bottom),
      paint,
    );
  }

  @override
  bool shouldRepaint(_HandlePainter old) =>
      old.pinned != pinned || old.start != start;
}
