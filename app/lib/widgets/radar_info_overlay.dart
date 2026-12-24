import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';

import '../src/clock.dart';
import '../src/rust/api/annotation.dart';
import '../src/rust/api/live.dart';
import '../src/rust/api/radar.dart';
import '../src/shortcut_keys.dart';
import '../src/storm3d_feed.dart';
import '../src/storm_feed.dart';
import '../src/warning_feed.dart';
import 'frame_errors.dart';
import 'live_radar.dart';
import 'radar_loop.dart';
import 'radar_view.dart';
import 'radar_viewport.dart';
import 'site_layer.dart';
import 'sweep_cache.dart';

// Metrics, in logical pixels. Keep in sync with
// `crates/darxen_render/src/annotate.rs`, which draws the same layout into
// `darxen-render` PNGs.

/// Gap between the view edge and a block, and between stacked blocks.
const kInfoMargin = 8.0;

/// Inside a block's box, around the text.
const kInfoPadding = 6.0;
const kInfoFontSize = 12.5;

/// Line advance as a multiple of [kInfoFontSize].
const kInfoLineHeight = 1.3;
const kInfoBoxColor = Color(0xB0000000);
const kInfoTextColor = Color(0xFFFFFFFF);
const kInfoErrorColor = Color(0xFFFF6E6E);
const kLegendBarWidth = 14.0;
const kLegendBarMaxHeight = 200.0;

/// Legend bar height as a fraction of the view height, below the maximum.
const kLegendBarHeightFraction = 0.4;
const kLegendTickLength = 3.0;

/// Gap between the bar and the tick labels (the tick mark sits in it).
const kLegendLabelGap = 5.0;

/// The bundled font (`assets/fonts/NotoSansMono-Regular.ttf`), the one
/// `darxen-render` draws with too. No decoration: without a `Material`
/// above (the car display), Flutter's default text style underlines in
/// yellow.
const infoTextStyle = TextStyle(
  fontFamily: 'NotoSansMono',
  fontSize: kInfoFontSize,
  height: kInfoLineHeight,
  color: kInfoTextColor,
  decoration: TextDecoration.none,
);

/// The compact HUD's legend bar: at most this tall, and at least
/// [kCompactLegendTopClearance] below the top of the view.
const kCompactLegendBarMaxHeight = 160.0;
const kCompactLegendTopClearance = 170.0;
const kCompactLegendBarMinHeight = 48.0;

/// [annotateFrame]'s signature, so tests can run without the Rust library.
typedef Annotator = Annotations Function({
  required FrameInfo info,
  Uint8List? paletteRgba,
  required AnnotationConfig config,
  String? siteIcao,
  int? localOffsetSeconds,
  String? localAbbrev,
  required FrameCut cut,
  required int sailsIndex,
});

/// The viewer's zone at a scan time: UTC offset in seconds and abbreviation.
typedef LocalZoneAt = (int offsetSeconds, String abbrev) Function(
  int epochSeconds,
);

/// The system zone at [epochSeconds], so a loop across a DST change labels
/// every frame with its own offset.
(int, String) systemZoneAt(int epochSeconds) {
  final t = DateTime.fromMillisecondsSinceEpoch(epochSeconds * 1000);
  return (t.timeZoneOffset.inSeconds, shortZoneName(t.timeZoneName));
}

/// [name] as an abbreviation: `EST`, `CEST`. Browsers (and Windows) name
/// zones in full, `Eastern Standard Time`: known names are shortened, and
/// other long or numeric ones (`GMT-5`) give `''`, which the annotations show
/// as the offset (`UTC−5`). Already-short names (Linux, macOS, Android) pass.
String shortZoneName(String name) {
  final trimmed = name.trim();
  if (RegExp(r'^[A-Za-z]{2,5}$').hasMatch(trimmed)) return trimmed;
  return _zoneAbbreviations[trimmed] ?? '';
}

/// Full zone names as browsers and Windows give them.
const _zoneAbbreviations = {
  'Eastern Standard Time': 'EST',
  'Eastern Daylight Time': 'EDT',
  'Central Standard Time': 'CST',
  'Central Daylight Time': 'CDT',
  'Mountain Standard Time': 'MST',
  'Mountain Daylight Time': 'MDT',
  'US Mountain Standard Time': 'MST',
  'Pacific Standard Time': 'PST',
  'Pacific Daylight Time': 'PDT',
  'Alaska Standard Time': 'AKST',
  'Alaska Daylight Time': 'AKDT',
  'Alaskan Standard Time': 'AKST',
  'Alaskan Daylight Time': 'AKDT',
  'Hawaii-Aleutian Standard Time': 'HST',
  'Hawaii-Aleutian Daylight Time': 'HDT',
  'Hawaiian Standard Time': 'HST',
  'Atlantic Standard Time': 'AST',
  'Atlantic Daylight Time': 'ADT',
  'Newfoundland Standard Time': 'NST',
  'Newfoundland Daylight Time': 'NDT',
  'Chamorro Standard Time': 'ChST',
  'Samoa Standard Time': 'SST',
  'Coordinated Universal Time': 'UTC',
  'Greenwich Mean Time': 'GMT',
  'British Summer Time': 'BST',
  'Irish Standard Time': 'IST',
  'Western European Standard Time': 'WET',
  'Western European Summer Time': 'WEST',
  'Central European Standard Time': 'CET',
  'Central European Summer Time': 'CEST',
  'Eastern European Standard Time': 'EET',
  'Eastern European Summer Time': 'EEST',
  'India Standard Time': 'IST',
  'Japan Standard Time': 'JST',
  'Korean Standard Time': 'KST',
  'China Standard Time': 'CST',
  'Australian Eastern Standard Time': 'AEST',
  'Australian Eastern Daylight Time': 'AEDT',
  'Australian Central Standard Time': 'ACST',
  'Australian Central Daylight Time': 'ACDT',
  'Australian Western Standard Time': 'AWST',
  'New Zealand Standard Time': 'NZST',
  'New Zealand Daylight Time': 'NZDT',
};

extension AnnotationConfigEdits on AnnotationConfig {
  AnnotationConfig copyWith({
    TimeDisplay? time,
    VelocityUnits? velocityUnits,
    bool? showSite,
    bool? showTimes,
    bool? showProduct,
    bool? showLegend,
    bool? showSails,
  }) => AnnotationConfig(
    time: time ?? this.time,
    velocityUnits: velocityUnits ?? this.velocityUnits,
    showSite: showSite ?? this.showSite,
    showTimes: showTimes ?? this.showTimes,
    showProduct: showProduct ?? this.showProduct,
    showLegend: showLegend ?? this.showLegend,
    showSails: showSails ?? this.showSails,
  );

  /// The compact HUD: with neither the site nor the product block, the
  /// legend moves to the bottom-left corner (clear of anything in the top
  /// left), and [NextUpdateLine] shrinks to the scan clock and loop
  /// position (`2:18 PM`, `7/12 · 2:18 PM`). Without [showTimes] the clock
  /// shows only away from the newest scan (`7/12 · 2:18 PM`): the car's
  /// card already gives the newest scan's time. Any profile can choose it;
  /// the car display does by default.
  bool get compactHud => !showSite && !showProduct;

  /// Both → UTC → local → both.
  AnnotationConfig withNextTimeDisplay() => copyWith(
    time: switch (time) {
      TimeDisplay.both => TimeDisplay.utc,
      TimeDisplay.utc => TimeDisplay.local,
      TimeDisplay.local => TimeDisplay.both,
    },
  );
}

/// `both`, `utc` or `local` (any case); anything else is [fallback].
TimeDisplay parseTimeDisplay(
  String value, {
  TimeDisplay fallback = TimeDisplay.both,
}) =>
    TimeDisplay.values
        .where((t) => t.name == value.toLowerCase())
        .firstOrNull ??
    fallback;

/// A scan's clock time: `2:18 PM` (local), `18:18Z` (UTC), or with both
/// `2:18 PM · 18:18Z`.
String scanClock(
  int epochSeconds,
  TimeDisplay time, {
  LocalZoneAt localZone = systemZoneAt,
}) {
  String two(int n) => n.toString().padLeft(2, '0');
  final utc = DateTime.fromMillisecondsSinceEpoch(
    epochSeconds * 1000,
    isUtc: true,
  );
  final z = '${two(utc.hour)}:${two(utc.minute)}Z';
  if (time == TimeDisplay.utc) return z;
  final (offset, _) = localZone(epochSeconds);
  final local = utc.add(Duration(seconds: offset));
  final hour = local.hour % 12 == 0 ? 12 : local.hour % 12;
  final clock = '$hour:${two(local.minute)} ${local.hour < 12 ? 'AM' : 'PM'}';
  return time == TimeDisplay.local ? clock : '$clock · $z';
}

/// The width of an [InfoBlock] showing [lines] at [textScaler], box
/// included: its longest line, or with [wrapped], its widest part between
/// ` · `s ([InfoBlock.breakOnlyAtSeparators]), the narrowest it can be
/// without breaking inside one. Kept for the lines last asked about: a loop
/// shows the same ones over and over.
double infoBlockWidth(
  List<String> lines, {
  bool wrapped = false,
  TextScaler textScaler = TextScaler.noScaling,
}) {
  final text = (wrapped ? lines.map(InfoBlock.breakOnlyAtSeparators) : lines)
      .join('\n');
  final key = (text, wrapped, textScaler);
  if (_blockWidths.isEmpty) {
    // Another font, other widths.
    PaintingBinding.instance.systemFonts
      ..removeListener(_blockWidths.clear)
      ..addListener(_blockWidths.clear);
  }
  final known = _blockWidths.remove(key);
  final width = known ?? _measureBlock(text, wrapped, textScaler);
  _blockWidths[key] = width;
  // Three a frame, for the longest loop.
  if (_blockWidths.length > 3 * RadarLoopPlayer.maxFrameCount) {
    _blockWidths.remove(_blockWidths.keys.first);
  }
  return width;
}

/// [infoBlockWidth]s, the one asked for longest ago first.
final Map<(String, bool, TextScaler), double> _blockWidths = {};

double _measureBlock(String text, bool wrapped, TextScaler textScaler) {
  final painter = TextPainter(
    text: TextSpan(text: text, style: infoTextStyle),
    textDirection: TextDirection.ltr,
    textScaler: textScaler,
  )..layout();
  final width = wrapped ? painter.minIntrinsicWidth : painter.maxIntrinsicWidth;
  painter.dispose();
  return width + 2 * kInfoPadding;
}

/// Whether the top-left block, broken only at its ` · `s, and the top-right
/// block need more than [width] side by side (with [kInfoMargin] between
/// them), at [textScaler]: large system text on a phone.
bool topBlocksCrowded({
  required List<String> left,
  required List<String> right,
  required double width,
  TextScaler textScaler = TextScaler.noScaling,
}) =>
    infoBlockWidth(left, wrapped: true, textScaler: textScaler) +
        kInfoMargin +
        infoBlockWidth(right, textScaler: textScaler) >
    width;

/// The time block when the full one crowds the site ([topBlocksCrowded]):
/// the scan's local time, bare (`10:55:43 AM`), and its local date.
List<String> compactScanTimes(
  int epochSeconds, {
  LocalZoneAt localZone = systemZoneAt,
}) {
  String two(int n) => n.toString().padLeft(2, '0');
  final (offset, _) = localZone(epochSeconds);
  final local = DateTime.fromMillisecondsSinceEpoch(
    epochSeconds * 1000,
    isUtc: true,
  ).add(Duration(seconds: offset));
  final hour = local.hour % 12 == 0 ? 12 : local.hour % 12;
  return [
    '$hour:${two(local.minute)}:${two(local.second)} '
        '${local.hour < 12 ? 'AM' : 'PM'}',
    '${local.year}-${two(local.month)}-${two(local.day)}',
  ];
}

/// A [RadarViewport] with a [RadarInfoOverlay] for whichever frame it shows.
///
/// The overlay sits outside the pan/zoom transform, so it stays put while the
/// map moves, and it keeps the last frame's text until the next frame is
/// drawn.
class AnnotatedRadarViewport extends StatefulWidget {
  const AnnotatedRadarViewport({
    super.key,
    required this.filePath,
    required this.config,
    this.siteIcao,
    this.bottomRight,
    this.sweeps,
    this.annotate = annotateFrame,
    this.localZone = systemZoneAt,
    this.onFrame,
    this.showSweep = true,
    this.smooth = false,
    this.loop = const [],
  });

  final String filePath;

  /// The loop [filePath] belongs to, for each frame's cut: with
  /// [AnnotationConfig.showSails], a SAILS repeat is labelled, and while any
  /// frame is one, every frame's product box keeps the labelled size
  /// ([RadarInfoOverlay.reserveSailsIndex]).
  final List<LiveFrameInfo> loop;

  /// `false` draws the map only, with the overlay cleared
  /// ([RadarInfoOverlay.cleared]).
  final bool showSweep;

  /// Draws the radar smoothed (see [RadarView.smooth]).
  final bool smooth;
  final ValueListenable<AnnotationConfig> config;

  /// Each frame as it is drawn (see `RadarView.onFrame`).
  final ValueChanged<RadarFrame>? onFrame;

  /// Preloaded sweeps to draw from (a loop's; see [RadarView.sweeps]).
  final SweepCache<RadarSweepResource>? sweeps;

  /// Replaces the file's site id (live sources know theirs).
  final String? siteIcao;

  /// Drawn in the bottom-right corner (the live next-update line).
  final Widget? bottomRight;
  final Annotator annotate;
  final LocalZoneAt localZone;

  @override
  State<AnnotatedRadarViewport> createState() => _AnnotatedRadarViewportState();
}

class _AnnotatedRadarViewportState extends State<AnnotatedRadarViewport> {
  RadarFrame? _frame;

  /// The warnings in effect within the view (see [warningSummary]).
  String? _warnings;

  /// Asks the warning feed for the loop's time span (or the frame's).
  void _coverWarnings(RadarFrame? frame) {
    final feed = WarningScope.read(context)?.feed;
    if (feed == null) return;
    final times = [for (final f in widget.loop) f.scanTimeEpoch.toInt()];
    if (times.isEmpty && frame != null)
      times.add(frame.info.volumeScanEpoch.toInt());
    if (times.isEmpty) return;
    feed.cover(
      oldestEpoch: times.reduce(math.min),
      newestEpoch: times.reduce(math.max),
    );
  }

  /// The file [_frame] was decoded from.
  String? _framePath;

  @override
  Widget build(BuildContext context) {
    // A preloaded loop frame is known now: label it in this same build,
    // rather than after `onFrame` triggers a second one.
    final ready = widget.sweeps?.ready(widget.filePath)?.frame;
    if (ready != null) _framePath = widget.filePath;
    final frame = _frame = ready ?? _frame;
    final shown = widget.loop.where((f) => f.path == _framePath).firstOrNull;
    final reserve = widget.loop.fold(
      0,
      (most, f) => math.max(most, f.sailsIndex),
    );
    _coverWarnings(frame);
    return Stack(
      fit: StackFit.expand,
      children: [
        RadarViewport(
          filePath: widget.filePath,
          sweeps: widget.sweeps,
          showSweep: widget.showSweep,
          smooth: widget.smooth,
          onWarningSummary: (summary) {
            if (mounted && summary != _warnings)
              setState(() => _warnings = summary);
          },
          onFrame: (frame) {
            if (mounted && !identical(frame, _frame)) {
              setState(() {
                _frame = frame;
                _framePath = widget.filePath;
              });
            }
            widget.onFrame?.call(frame);
          },
        ),
        // A layer of its own: the countdown in it changes every second, and
        // nothing around it need be painted again for that.
        if (frame != null)
          RepaintBoundary(
            child: ValueListenableBuilder(
              valueListenable: widget.config,
              builder: (context, config, _) => RadarInfoOverlay(
                frame: frame,
                config: config,
                insets: InfoInsets.of(context),
                siteIcao: widget.siteIcao,
                bottomRight: widget.bottomRight,
                annotate: widget.annotate,
                localZone: widget.localZone,
                cleared: !widget.showSweep,
                cut: shown?.cut ?? FrameCut.unknown,
                sailsIndex: shown?.sailsIndex ?? 0,
                reserveSailsIndex: reserve,
                warnings: _warnings,
              ),
            ),
          ),
      ],
    );
  }
}

/// Keeps the overlay's corner blocks and legend inside part of the map (as
/// well as clear of the system bars, which [of] adds): the car display's
/// visible area, clear of the host's status bar and controls,
/// while the map itself still fills the screen.
///
/// The host reports one rectangle, so a card in its top-left corner insets
/// the whole left edge although the map below the card is clear: the
/// compact HUD's legend ([AnnotationConfigEdits.compactHud]) keeps to the
/// view's left edge, and only its bottom follows the insets.
class InfoInsets extends InheritedWidget {
  const InfoInsets({super.key, required this.insets, required super.child});

  final EdgeInsets insets;

  /// The insets above [context], and at least the system bars and cutouts
  /// left there (`MediaQuery.paddingOf`: the window is drawn edge to edge,
  /// and a docked bar removes the inset it takes).
  static EdgeInsets of(BuildContext context) {
    final given =
        context.dependOnInheritedWidgetOfExactType<InfoInsets>()?.insets ??
        EdgeInsets.zero;
    final bars = MediaQuery.paddingOf(context);
    return EdgeInsets.fromLTRB(
      math.max(given.left, bars.left),
      math.max(given.top, bars.top),
      math.max(given.right, bars.right),
      math.max(given.bottom, bars.bottom),
    );
  }

  @override
  bool updateShouldNotify(InfoInsets oldWidget) => insets != oldWidget.insets;
}

/// Annotations over a radar view: site and VCP (top left),
/// scan and product times (top right), product and maximum (bottom left), a
/// colour legend under the site, and an optional [bottomRight] widget.
///
/// The text comes from Rust ([annotateFrame], shared with `darxen-render`)
/// and is kept with each frame until [config] or [siteIcao] changes.
/// The overlay ignores pointer events, so gestures reach the map beneath.
class RadarInfoOverlay extends StatefulWidget {
  const RadarInfoOverlay({
    super.key,
    required this.frame,
    required this.config,
    this.insets = EdgeInsets.zero,
    this.siteIcao,
    this.bottomRight,
    this.annotate = annotateFrame,
    this.localZone = systemZoneAt,
    this.cleared = false,
    this.cut = FrameCut.unknown,
    this.sailsIndex = 0,
    this.reserveSailsIndex = 0,
    this.warnings,
  });

  final RadarFrame frame;

  /// The warnings in effect within the view (`2 tornado · 3 severe`): a
  /// line under the site and VCP.
  final String? warnings;

  /// What [frame] is within its loop: with [AnnotationConfig.showSails], a
  /// SAILS repeat ends the product line with `· SAILS` (`· SAILS 2`…).
  final FrameCut cut;
  final int sailsIndex;

  /// The highest SAILS index in the loop, 0 for none. While the loop has a
  /// repeat, the product box is sized for this frame's line with that label,
  /// so the box (and any wrap) stays put as frames alternate.
  final int reserveSailsIndex;

  /// The radar is cleared (a stale source held back): the site and time
  /// blocks show `—`, and the product line and legend are hidden.
  final bool cleared;
  final AnnotationConfig config;

  /// The part of the view to keep the blocks in ([InfoInsets]).
  final EdgeInsets insets;
  final String? siteIcao;
  final Widget? bottomRight;
  final Annotator annotate;
  final LocalZoneAt localZone;

  @override
  State<RadarInfoOverlay> createState() => _RadarInfoOverlayState();
}

/// A frame's text, and what it was made for.
class _Annotated {
  const _Annotated(this.key, this.annotations, this.reserve);

  final Object key;
  final Annotations annotations;

  /// The product line as a SAILS repeat would show it, for sizing.
  final List<String>? reserve;
}

class _RadarInfoOverlayState extends State<RadarInfoOverlay> {
  /// Each frame's text, for as long as the frame is kept: a loop shows it
  /// again on every pass.
  final Expando<_Annotated> _annotated = Expando();

  _Annotated get _current {
    final config = widget.config;
    final key = (
      config,
      widget.siteIcao,
      widget.cut,
      widget.sailsIndex,
      widget.reserveSailsIndex,
    );
    final cached = _annotated[widget.frame];
    if (cached != null && cached.key == key) return cached;
    final info = widget.frame.info;
    final (offset, abbrev) = widget.localZone(info.volumeScanEpoch.toInt());
    Annotations annotate(
      FrameCut cut,
      int sailsIndex, {
      required bool legend,
    }) => widget.annotate(
      info: info,
      paletteRgba: legend && config.showLegend
          ? widget.frame.paletteRgba
          : null,
      config: config,
      siteIcao: widget.siteIcao,
      localOffsetSeconds: offset,
      localAbbrev: abbrev.isEmpty ? null : abbrev,
      cut: cut,
      sailsIndex: sailsIndex,
    );
    final reserve = widget.reserveSailsIndex;
    return _annotated[widget.frame] = _Annotated(
      key,
      annotate(widget.cut, widget.sailsIndex, legend: true),
      reserve > 0 && config.showProduct && config.showSails
          ? annotate(FrameCut.supplemental, reserve, legend: false).blocks
                .where((b) => b.corner == Corner.bottomLeft)
                .firstOrNull
                ?.lines
          : null,
    );
  }

  @override
  Widget build(BuildContext context) {
    final current = _current;
    final annotations = current.annotations;
    List<String>? lines(Corner corner) =>
        annotations.blocks.where((b) => b.corner == corner).firstOrNull?.lines;
    final cleared = widget.cleared;
    final warnings = widget.warnings;
    final siteLines = lines(Corner.topLeft);
    final topLeftLines = cleared ? const ['—'] : [...?siteLines, ?warnings];
    final topLeft = topLeftLines.isEmpty ? null : topLeftLines;
    final fullTimes = cleared ? const ['—'] : lines(Corner.topRight);
    final textScaler =
        MediaQuery.maybeTextScalerOf(context) ?? TextScaler.noScaling;
    final bottomLeft = cleared ? null : lines(Corner.bottomLeft);
    final reserve = cleared ? null : current.reserve;
    final legend = cleared ? null : annotations.legend;
    final bottomRight = widget.bottomRight;

    final insets = widget.insets;
    final compact = widget.config.compactHud;

    // Display only: taps and drags pass through to the map, except where a
    // bottom-right widget takes them (the status line's notice). Each info
    // block ignores the pointer itself ([InfoBlock]).
    return LayoutBuilder(
      builder: (context, constraints) {
        final height = math.max(0.0, constraints.maxHeight - insets.vertical);
        final width = math.max(0.0, constraints.maxWidth - insets.horizontal);
        final barHeight = compact
            ? math.max(
                kCompactLegendBarMinHeight,
                math.min(
                  kCompactLegendBarMaxHeight,
                  constraints.maxHeight - kCompactLegendTopClearance,
                ),
              )
            : math.min(kLegendBarMaxHeight, height * kLegendBarHeightFraction);
        final legendBox = legend == null
            ? null
            : RadarLegend(
                legend: legend,
                paletteRgba: widget.frame.paletteRgba,
                barHeight: barHeight,
              );
        // The full time block, unless it squeezes the site block (large
        // system text on a phone): then the bare local time. A chosen
        // UTC-only display is kept.
        final crowded =
            !cleared &&
            fullTimes != null &&
            topLeft != null &&
            widget.config.time != TimeDisplay.utc &&
            topBlocksCrowded(
              left: topLeft,
              right: fullTimes,
              width: math.max(0, width - 2 * kInfoMargin),
              textScaler: textScaler,
            );
        final topRight = crowded
            ? compactScanTimes(
                widget.frame.info.volumeScanEpoch.toInt(),
                localZone: widget.localZone,
              )
            : fullTimes;
        final left = insets.left + kInfoMargin;
        final right = insets.right + kInfoMargin;
        final top = insets.top + kInfoMargin;
        final bottom = insets.bottom + kInfoMargin;
        return Stack(
          fit: StackFit.expand,
          children: [
            // Side by side: a long site or warnings line wraps (after a
            // `·`) rather than running under the top-right block.
            if (topLeft != null ||
                (legendBox != null && !compact) ||
                topRight != null)
              Positioned(
                left: left,
                right: right,
                top: top,
                child: Row(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Expanded(
                      child: Align(
                        alignment: Alignment.topLeft,
                        child: IgnorePointer(
                          child: Column(
                            crossAxisAlignment: CrossAxisAlignment.start,
                            mainAxisSize: MainAxisSize.min,
                            children: [
                              if (topLeft != null)
                                InfoBlock(lines: topLeft, wrap: true),
                              if (!compact &&
                                  topLeft != null &&
                                  legendBox != null)
                                const SizedBox(height: kInfoMargin),
                              if (!compact && legendBox != null) legendBox,
                            ],
                          ),
                        ),
                      ),
                    ),
                    if (topRight != null) ...[
                      const SizedBox(width: kInfoMargin),
                      InfoBlock(lines: topRight),
                    ],
                  ],
                ),
              ),
            // The compact legend: the view's own left edge (see
            // [InfoInsets]).
            if (compact && legendBox != null)
              Positioned(
                key: const Key('compactLegend'),
                left: kInfoMargin,
                bottom: bottom,
                child: IgnorePointer(child: legendBox),
              ),
            // Side by side, a long product line wrapping (after a `·`)
            // rather than running under the bottom-right block; stacked,
            // the bottom-right block above, when even wrapped they don't
            // fit (large system text on a phone).
            if (bottomLeft != null || bottomRight != null)
              Positioned(
                left: left,
                right: right,
                top: top,
                bottom: bottom,
                child: CustomMultiChildLayout(
                  delegate: BottomBlocksLayout(
                    productMinWidth: bottomLeft == null
                        ? 0
                        : infoBlockWidth(
                            [...bottomLeft, ...?reserve],
                            wrapped: true,
                            textScaler: textScaler,
                          ),
                  ),
                  children: [
                    if (bottomLeft != null)
                      LayoutId(
                        id: BottomBlocksLayout.product,
                        child: InfoBlock(
                          key: const Key('productBlock'),
                          lines: bottomLeft,
                          reserve: reserve,
                          wrap: true,
                        ),
                      ),
                    if (bottomRight != null)
                      LayoutId(
                        id: BottomBlocksLayout.status,
                        child: bottomRight,
                      ),
                  ],
                ),
              ),
          ],
        );
      },
    );
  }
}

/// The bottom corners: the product block (bottom left) and the status
/// (bottom right), side by side while the product block fits beside the
/// status at its [productMinWidth] (broken only at its ` · `s), otherwise
/// the status stacked above it, both still in their corners.
class BottomBlocksLayout extends MultiChildLayoutDelegate {
  BottomBlocksLayout({required this.productMinWidth});

  static const product = 'product';
  static const status = 'status';

  final double productMinWidth;

  @override
  void performLayout(Size size) {
    final loose = BoxConstraints.loose(size);
    final statusSize = hasChild(status) ? layoutChild(status, loose) : null;
    if (!hasChild(product)) {
      if (statusSize != null) {
        positionChild(
          status,
          Offset(
            size.width - statusSize.width,
            size.height - statusSize.height,
          ),
        );
      }
      return;
    }
    final sideBySide =
        statusSize == null ||
        productMinWidth + kInfoMargin + statusSize.width <= size.width;
    final productSize = layoutChild(
      product,
      loose.copyWith(
        maxWidth: sideBySide && statusSize != null
            ? size.width - kInfoMargin - statusSize.width
            : size.width,
      ),
    );
    positionChild(product, Offset(0, size.height - productSize.height));
    if (statusSize == null) return;
    positionChild(
      status,
      Offset(
        size.width - statusSize.width,
        size.height -
            statusSize.height -
            (sideBySide ? 0 : productSize.height + kInfoMargin),
      ),
    );
  }

  @override
  bool shouldRelayout(BottomBlocksLayout oldDelegate) =>
      productMinWidth != oldDelegate.productMinWidth;
}

/// Lines of text in a translucent box. Display only: it ignores the
/// pointer, so the map beneath takes taps and drags.
class InfoBlock extends StatelessWidget {
  const InfoBlock({
    super.key,
    required this.lines,
    this.color = kInfoTextColor,
    this.reserve,
    this.wrap = false,
  });

  final List<String> lines;
  final Color color;

  /// Other lines the box is also sized for (laid out, not drawn), so it
  /// keeps one size while its text changes; the text sits at its top.
  final List<String>? reserve;

  /// Breaks a line that doesn't fit after a ` · `, never inside a part
  /// (`max 53 dBZ` stays whole).
  final bool wrap;

  /// [line] with the spaces inside each ` · ` part made non-breaking.
  static String breakOnlyAtSeparators(String line) => line
      .split(' · ')
      .map((part) => part.replaceAll(' ', '\u00A0'))
      .join('\u00A0· ');

  Text _text(List<String> lines) => Text(
    (wrap ? lines.map(breakOnlyAtSeparators) : lines).join('\n'),
    textDirection: TextDirection.ltr,
    softWrap: wrap,
    // A wrapped block hugs its longest line rather than the space it had.
    textWidthBasis: TextWidthBasis.longestLine,
    style: infoTextStyle.copyWith(color: color),
  );

  @override
  Widget build(BuildContext context) {
    final reserve = this.reserve;
    return IgnorePointer(
      child: InfoBox(
        child: reserve == null
            ? _text(lines)
            : Stack(
                children: [
                  Visibility(
                    visible: false,
                    maintainSize: true,
                    maintainAnimation: true,
                    maintainState: true,
                    child: _text(reserve),
                  ),
                  _text(lines),
                ],
              ),
      ),
    );
  }
}

/// The translucent box behind every block.
class InfoBox extends StatelessWidget {
  const InfoBox({super.key, required this.child});

  final Widget child;

  @override
  Widget build(BuildContext context) {
    return DecoratedBox(
      decoration: const BoxDecoration(color: kInfoBoxColor),
      child: Padding(padding: const EdgeInsets.all(kInfoPadding), child: child),
    );
  }
}

/// A vertical colour bar from [Legend.lastLevel] (top) to
/// [Legend.firstLevel] (bottom) in the frame's own palette, with tick labels
/// to its right and the units above; or, for a categorical legend (HCA), a
/// column of swatches with each class's short code.
///
/// In its own layer, with its tick labels laid out once per distinct legend,
/// so stepping through a loop of one product neither re-lays out text nor
/// repaints the bar.
class RadarLegend extends StatefulWidget {
  const RadarLegend({
    super.key,
    required this.legend,
    required this.paletteRgba,
    required this.barHeight,
  });

  final Legend legend;

  /// The frame's 256 straight-alpha RGBA entries.
  final Uint8List paletteRgba;
  final double barHeight;

  /// Paint calls of the bar and labels so far (for tests).
  @visibleForTesting
  static int get paintCount => _LegendPainter.paintCount;

  @visibleForTesting
  static set paintCount(int value) => _LegendPainter.paintCount = value;

  @override
  State<RadarLegend> createState() => _RadarLegendState();
}

/// Whether two legends draw the same (generated classes compare lists by
/// identity, and every frame brings new lists).
bool sameLegend(Legend a, Legend b) =>
    identical(a, b) ||
    a.units == b.units &&
        a.firstLevel == b.firstLevel &&
        a.lastLevel == b.lastLevel &&
        a.ticks.length == b.ticks.length &&
        [
          for (var i = 0; i < a.ticks.length; i++)
            a.ticks[i].level == b.ticks[i].level &&
                a.ticks[i].label == b.ticks[i].label,
        ].every((same) => same) &&
        a.categories.length == b.categories.length &&
        [
          for (var i = 0; i < a.categories.length; i++)
            a.categories[i].level == b.categories[i].level &&
                a.categories[i].short == b.categories[i].short,
        ].every((same) => same);

class _RadarLegendState extends State<RadarLegend> {
  Legend? _laidOutFor;
  List<TextPainter> _labels = const [];

  List<TextPainter> _labelsFor(Legend legend) {
    final cached = _laidOutFor;
    if (cached != null && sameLegend(cached, legend)) return _labels;
    for (final label in _labels) {
      label.dispose();
    }
    _laidOutFor = legend;
    return _labels = [
      for (final tick in legend.ticks)
        TextPainter(
          text: TextSpan(text: tick.label, style: infoTextStyle),
          textDirection: TextDirection.ltr,
        )..layout(),
    ];
  }

  @override
  void dispose() {
    for (final label in _labels) {
      label.dispose();
    }
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final legend = widget.legend;
    final paletteRgba = widget.paletteRgba;
    final barHeight = widget.barHeight;
    const line = kInfoFontSize * kInfoLineHeight;
    if (legend.categories.isNotEmpty) {
      // One swatch and code per class, as `darxen-render` draws them.
      Color colorOf(int level) {
        final i = level * 4;
        if (i + 3 >= paletteRgba.length) return const Color(0x00000000);
        return Color.fromARGB(
          paletteRgba[i + 3],
          paletteRgba[i],
          paletteRgba[i + 1],
          paletteRgba[i + 2],
        );
      }

      return RepaintBoundary(
        child: InfoBox(
          child: Column(
            key: const Key('categoryLegend'),
            crossAxisAlignment: CrossAxisAlignment.start,
            mainAxisSize: MainAxisSize.min,
            children: [
              Text(
                legend.units,
                textDirection: TextDirection.ltr,
                style: infoTextStyle,
              ),
              for (final c in legend.categories)
                SizedBox(
                  height: line,
                  child: Row(
                    mainAxisSize: MainAxisSize.min,
                    textDirection: TextDirection.ltr,
                    children: [
                      Container(
                        width: kLegendBarWidth,
                        height: line - 4,
                        color: colorOf(c.level),
                      ),
                      const SizedBox(width: kLegendLabelGap),
                      Text(
                        c.short,
                        textDirection: TextDirection.ltr,
                        style: infoTextStyle,
                      ),
                    ],
                  ),
                ),
            ],
          ),
        ),
      );
    }
    final labels = _labelsFor(legend);
    final labelsWidth = labels.fold(0.0, (w, p) => math.max(w, p.width));
    return RepaintBoundary(
      child: InfoBox(
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          mainAxisSize: MainAxisSize.min,
          children: [
            Text(
              legend.units,
              textDirection: TextDirection.ltr,
              style: infoTextStyle,
            ),
            CustomPaint(
              // Half a line below the bar for the lowest label to overhang.
              size: Size(
                kLegendBarWidth + kLegendLabelGap + labelsWidth,
                barHeight + line / 2,
              ),
              painter: _LegendPainter(legend, paletteRgba, barHeight, labels),
            ),
          ],
        ),
      ),
    );
  }
}

class _LegendPainter extends CustomPainter {
  _LegendPainter(this.legend, this.palette, this.barHeight, this.labels);

  final Legend legend;
  final Uint8List palette;
  final double barHeight;
  final List<TextPainter> labels;

  static int paintCount = 0;

  @override
  void paint(Canvas canvas, Size size) {
    paintCount++;
    final first = legend.firstLevel.toDouble();
    final last = legend.lastLevel.toDouble();
    final span = last - first + 1;
    final paint = Paint();
    final rows = barHeight.ceil();
    for (var row = 0; row < rows; row++) {
      final t = (row + 0.5) / barHeight;
      final level = (last - t * span).floor().clamp(first, last).toInt();
      final i = level * 4;
      if (i + 3 >= palette.length) continue;
      paint.color = Color.fromARGB(
        palette[i + 3],
        palette[i],
        palette[i + 1],
        palette[i + 2],
      );
      final bottom = math.min(row + 1.0, barHeight);
      canvas.drawRect(
        Rect.fromLTRB(0, row.toDouble(), kLegendBarWidth, bottom),
        paint,
      );
    }

    const line = kInfoFontSize * kInfoLineHeight;
    paint.color = kInfoTextColor;
    double yOf(int level) => (last - level + 0.5) / span * barHeight;
    final (every, anchor) = labelStride(legend, yOf, line);
    for (final (i, tick) in legend.ticks.indexed) {
      final y = yOf(tick.level);
      canvas.drawRect(
        Rect.fromLTWH(kLegendBarWidth, y - 0.5, kLegendTickLength, 1),
        paint,
      );
      if ((i - anchor) % every == 0) {
        final label = labels[i];
        label.paint(
          canvas,
          Offset(kLegendBarWidth + kLegendLabelGap, y - label.height / 2),
        );
      }
    }
  }

  @override
  bool shouldRepaint(_LegendPainter old) =>
      !sameLegend(old.legend, legend) ||
      !listEquals(old.palette, palette) ||
      old.barHeight != barHeight;
}

/// Which legend ticks get labels, as `(every, anchor)`: as many as fit
/// [line] apart, evenly (every tick, every second, every third…), counted
/// from the `0` tick (velocity) or the lowest. Mirrors `label_stride` in
/// `crates/darxen_render/src/annotate.rs`.
@visibleForTesting
(int, int) labelStride(
  Legend legend,
  double Function(int level) yOf,
  double line,
) {
  final ticks = legend.ticks;
  final anchor = math.max(0, ticks.indexWhere((t) => t.label == '0'));
  if (ticks.length < 2) return (1, anchor);
  final spacing = (yOf(ticks[0].level) - yOf(ticks[1].level)).abs();
  final every = spacing > 0 ? math.max(1, (line / spacing).ceil()) : 1;
  return (every, anchor);
}

/// `Next update 02:23`, counting down to the live source's next check. A
/// failure ([FrameError.ofLive]) goes under it as a [FrameErrorLine]
/// (`Couldn't reach the radar server. Showing saved scans.`), or replaces it
/// when there are no frames; `offline (cached)` is left for an offline
/// update without errors. With a [player], the loop label
/// ([loopLabel], e.g. `7/12 · 1×`) goes on the first line.
///
/// Ticks with its own one-second timer, so only this line rebuilds.
///
/// With the compact HUD ([config]'s [AnnotationConfigEdits.compactHud]), one
/// line without the countdown: the shown scan's clock time ([scanClock]),
/// after the loop position while looping and with `offline` when the server
/// is unreachable: `2:18 PM`, `7/12 · 2:18 PM`, `2:18 PM · offline`. With
/// no frames, a failure's short message alone.
/// Without the config's `showTimes`, the clock goes with the loop position:
/// on the newest scan the line is empty and not drawn.
class NextUpdateLine extends StatefulWidget {
  const NextUpdateLine({
    super.key,
    required this.controller,
    this.player,
    this.config,
    this.localZone = systemZoneAt,
  });

  final LiveRadarController controller;
  final RadarLoopPlayer? player;

  /// The overlay's settings: the compact layout and its time display.
  final ValueListenable<AnnotationConfig>? config;
  final LocalZoneAt localZone;

  @override
  State<NextUpdateLine> createState() => _NextUpdateLineState();
}

class _NextUpdateLineState extends State<NextUpdateLine> {
  late final Timer _timer;

  @override
  void initState() {
    super.initState();
    // Compact, there is no countdown to tick.
    _timer = Timer.periodic(const Duration(seconds: 1), (_) {
      if (!(widget.config?.value.compactHud ?? false)) setState(() {});
    });
  }

  @override
  void dispose() {
    _timer.cancel();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return ListenableBuilder(
      listenable: Listenable.merge([
        widget.controller,
        ?widget.player,
        ?widget.config,
      ]),
      builder: (context, _) {
        final controller = widget.controller;
        final player = widget.player;
        final config = widget.config?.value;
        final update = controller.lastUpdate;
        final failure = FrameError.ofLive(controller);
        final compact = config?.compactHud ?? false;
        if (update == null || (failure != null && controller.frames.isEmpty)) {
          if (failure != null) {
            return FrameErrorLine(error: failure);
          }
          return InfoBlock(lines: ['${controller.label} · loading…']);
        }
        if (config != null && compact) {
          final shown = controller.selectedFrame;
          final position = player == null ? null : compactLoopLabel(player);
          final clockShown = config.showTimes || position != null;
          if (!clockShown && !update.offline) return const SizedBox.shrink();
          return InfoBlock(
            key: const Key('compactStatus'),
            lines: [
              [
                ?position,
                if (shown != null && clockShown)
                  scanClock(
                    shown.scanTimeEpoch.toInt(),
                    config.time,
                    localZone: widget.localZone,
                  ),
                if (update.offline) 'offline',
              ].join(' · '),
            ],
          );
        }
        final label = player == null ? null : loopLabel(player);
        final now = clock.now().millisecondsSinceEpoch ~/ 1000;
        final remaining = update.nextCheckEpoch.toInt() - now;
        final block = InfoBlock(
          lines: [
            ?label,
            remaining > 0 ? 'Next update ${countdown(remaining)}' : 'Checking…',
            if (update.offline && failure == null) 'offline (cached)',
          ],
        );
        if (failure == null) return block;
        // Scans are on screen, and the server can't be reached (or the
        // device can't keep them): say so under the usual lines.
        return Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.end,
          children: [
            block,
            FrameErrorLine(error: failure),
          ],
        );
      },
    );
  }
}

/// The compact HUD's loop position: `7/12`, `buffering 5/12`;
/// `null` when following the newest scan (stopped on the last frame) or for
/// a single frame.
String? compactLoopLabel(RadarLoopPlayer player) {
  final n = player.length;
  if (n < 2) return null;
  final position = '${player.index + 1}/$n';
  if (player.buffering) return 'buffering $position';
  if (player.playing) return position;
  return player.index == n - 1 ? null : position;
}

/// Seconds → `mm:ss` (`02:23`).
@visibleForTesting
String countdown(int seconds) {
  String two(int n) => n.toString().padLeft(2, '0');
  return '${two(seconds ~/ 60)}:${two(seconds % 60)}';
}

/// Keyboard shortcuts for the annotations: `T` cycles the time display
/// (both → UTC → local), `L` shows or hides the legend, `S` shows or
/// hides the radar sites (with a [SitePickerScope] above), `W` the
/// warning polygons (with a [WarningScope] above), `K` the storm cells
/// (with a [StormScope] above), and `D` the 3D view (with a
/// [Storm3DScope] above, at a WSR-88D).
class RadarInfoShortcuts extends StatelessWidget {
  const RadarInfoShortcuts({
    super.key,
    required this.config,
    required this.child,
  });

  final ValueNotifier<AnnotationConfig> config;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    return Focus(
      autofocus: true,
      onKeyEvent: (node, event) {
        if (event is! KeyDownEvent || isChordPressed)
          return KeyEventResult.ignored;
        final key = event.logicalKey;
        if (key == LogicalKeyboardKey.keyT) {
          config.value = config.value.withNextTimeDisplay();
        } else if (key == LogicalKeyboardKey.keyL) {
          config.value = config.value.copyWith(
            showLegend: !config.value.showLegend,
          );
        } else if (key == LogicalKeyboardKey.keyS &&
            SitePickerScope.read(context) != null) {
          SitePickerScope.read(context)!.toggleSites();
        } else if (key == LogicalKeyboardKey.keyW &&
            WarningScope.read(context) != null) {
          WarningScope.read(context)!.toggle();
        } else if (key == LogicalKeyboardKey.keyK &&
            StormScope.read(context) != null) {
          StormScope.read(context)!.toggle();
        } else if (key == LogicalKeyboardKey.keyD &&
            Storm3DScope.read(context)?.unavailableReason == null &&
            Storm3DScope.read(context)?.site != null) {
          Storm3DScope.read(context)!.toggle();
        } else {
          return KeyEventResult.ignored;
        }
        return KeyEventResult.handled;
      },
      child: child,
    );
  }
}
