import 'dart:async';
import 'dart:typed_data';

import 'package:clock/clock.dart';
import 'package:darxen/src/rust/api/annotation.dart';
import 'package:darxen/src/rust/api/live.dart';
import 'package:darxen/src/rust/api/radar.dart';
import 'package:darxen/widgets/live_radar.dart';
import 'package:darxen/widgets/radar_info_overlay.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';

/// A 1 × 1 frame with the mock sweep's metadata (no Rust needed).
RadarFrame mockFrame({int scanEpoch = 0}) => RadarFrame(
  siteId: 'MOCK',
  siteLat: 27.705,
  siteLon: -82.402,
  info: FrameInfo(
    elevationNumber: 1,
    siteIcao: 'MOCK',
    productCode: 94,
    vcp: 215,
    operationalMode: 2,
    elevationDeg: 0.5,
    volumeScanEpoch: scanEpoch,
    generationEpoch: scanEpoch + 30,
    volumeScanNumber: 1,
    radarHeightFt: 122,
    maxDbz: 94.5,
    scaleKind: ScaleKind.linear,
    scaleA: -32,
    scaleB: 0.5,
    scaleC: 0,
    scaleD: 0,
    scaleFlag: false,
    scaleFirstLevel: 0,
    scaleLastLevel: 0,
    scaleCodes: Uint16List(0),
  ),
  grid: false,
  textureWidth: 1,
  textureHeight: 1,
  numRadials: 1,
  numBins: 1,
  firstBinKm: 0,
  binSizeKm: 1,
  cols: 0,
  rows: 0,
  cellKm: 0,
  maxRangeKm: 1,
  radialBytes: Uint8List(4),
  paletteRgba: Uint8List.fromList([
    for (var l = 0; l < 256; l++) ...[l, 0, 0, l < 2 ? 0 : 255],
  ]),
  smoothable: true,
  codePaletteRgba: Uint8List.fromList([
    for (var c = 0; c < 256; c++) ...[c, 0, 0, c < 1 ? 0 : 255],
  ]),
);

const baseConfig = AnnotationConfig(
  time: TimeDisplay.both,
  velocityUnits: VelocityUnits.knots,
  showSite: true,
  showTimes: true,
  showProduct: true,
  showLegend: true,
  showSails: false,
);

/// One recorded [Annotator] call.
typedef Call = ({
  FrameInfo info,
  Uint8List? palette,
  AnnotationConfig config,
  String? siteIcao,
  int? offset,
  String? abbrev,
  FrameCut cut,
  int sailsIndex,
});

/// Stands in for Rust's `annotate_frame`: records each call and returns text
/// that names the inputs, so tests can see what reached it.
class FakeAnnotator {
  final calls = <Call>[];

  Annotations call({
    required FrameInfo info,
    Uint8List? paletteRgba,
    required AnnotationConfig config,
    String? siteIcao,
    int? localOffsetSeconds,
    String? localAbbrev,
    required FrameCut cut,
    required int sailsIndex,
  }) {
    calls.add((
      info: info,
      palette: paletteRgba,
      config: config,
      siteIcao: siteIcao,
      offset: localOffsetSeconds,
      abbrev: localAbbrev,
      cut: cut,
      sailsIndex: sailsIndex,
    ));
    final sails = switch ((config.showSails, cut, sailsIndex)) {
      (true, FrameCut.supplemental, 1) => ' · SAILS',
      (true, FrameCut.supplemental, final i) => ' · SAILS $i',
      _ => '',
    };
    return Annotations(
      blocks: [
        if (config.showSite)
          AnnotationBlock(
            corner: Corner.topLeft,
            lines: [siteIcao ?? info.siteIcao, 'VCP ${info.vcp} · Precip'],
          ),
        if (config.showTimes)
          AnnotationBlock(
            corner: Corner.topRight,
            lines: [fakeTimeLine(config.time), 'date'],
          ),
        if (config.showProduct)
          AnnotationBlock(
            corner: Corner.bottomLeft,
            lines: ['BR 0.5° · max 95 dBZ$sails'],
          ),
      ],
      legend: paletteRgba == null
          ? null
          : const Legend(
              units: 'DBZ',
              firstLevel: 76,
              lastLevel: 255,
              ticks: [
                LegendTick(level: 86, label: '10'),
                LegendTick(level: 106, label: '20'),
              ],
              categories: [],
            ),
    );
  }
}

/// The fake's first time line: with both UTC and local times it is the
/// widest, as the real one is.
String fakeTimeLine(TimeDisplay time) =>
    time == TimeDisplay.both ? 'VT both UTC and local' : 'VT ${time.name}';

/// The fake's whole time block.
String fakeTimes(TimeDisplay time) => '${fakeTimeLine(time)}\ndate';

(int, String) est(int epochSeconds) => (-5 * 3600, 'EST');

/// [text] as a wrapping [InfoBlock] shows it: line by line, breakable only
/// at a ` · `.
String wrapped(String text) =>
    text.split('\n').map(InfoBlock.breakOnlyAtSeparators).join('\n');

void main() {
  late FakeAnnotator annotator;

  setUp(() => annotator = FakeAnnotator());

  Widget overlay(
    RadarFrame frame,
    AnnotationConfig config, {
    String? siteIcao,
    Widget? bottomRight,
    EdgeInsets insets = EdgeInsets.zero,
    String? warnings,
    double width = 800,
  }) => Directionality(
    textDirection: TextDirection.ltr,
    child: SizedBox(
      width: width,
      height: 600,
      child: RadarInfoOverlay(
        frame: frame,
        config: config,
        siteIcao: siteIcao,
        warnings: warnings,
        bottomRight: bottomRight,
        insets: insets,
        annotate: annotator.call,
        localZone: est,
      ),
    ),
  );

  Rect boxOf(WidgetTester tester, String text) => tester.getRect(
    find.ancestor(of: find.text(text), matching: find.byType(InfoBox)).first,
  );

  testWidgets('a long warnings line wraps beside the time block', (
    tester,
  ) async {
    const warnings = '⚠ 1 tornado · 1 extreme wind (IEM)';
    final text = wrapped('MOCK\nVCP 215 · Precip\n$warnings');
    await tester.pumpWidget(
      Center(child: overlay(mockFrame(), baseConfig, warnings: warnings)),
    );
    final oneLine = boxOf(tester, text).height;
    await tester.pumpWidget(
      Center(
        child: overlay(mockFrame(), baseConfig, warnings: warnings, width: 600),
      ),
    );
    final topLeft = boxOf(tester, text);
    final topRight = boxOf(tester, fakeTimes(TimeDisplay.both));
    expect(
      topLeft.right,
      lessThanOrEqualTo(topRight.left - kInfoMargin),
      reason: 'no overlap',
    );
    expect(topLeft.top, topRight.top);
    expect(
      topLeft.height,
      greaterThan(oneLine),
      reason: 'the warnings line broke after its `·`',
    );
  });

  group('large system text', () {
    Widget scaled(Widget child, double scale) => MediaQuery(
      data: MediaQueryData(textScaler: TextScaler.linear(scale)),
      child: Center(child: child),
    );

    testWidgets(
      'the times go bare and local when they would squeeze the site',
      (tester) async {
        final site = wrapped('MOCK\nVCP 215 · Precip');
        // Scan time 0: 7 PM EST the evening before.
        const compactTimes = '7:00:00 PM\n1969-12-31';
        // The test font is wide: `VT local` crowds the site only below 473.
        for (final (time, width) in [
          (TimeDisplay.local, 440.0),
          (TimeDisplay.both, 540.0),
        ]) {
          await tester.pumpWidget(
            scaled(
              overlay(
                mockFrame(),
                baseConfig.copyWith(time: time),
                width: width,
              ),
              2,
            ),
          );
          expect(find.text(compactTimes), findsOneWidget, reason: '$time');
          expect(find.text(fakeTimes(time)), findsNothing);
        }
        final topLeft = boxOf(tester, site);
        final topRight = boxOf(tester, compactTimes);
        expect(topLeft.right, lessThanOrEqualTo(topRight.left - kInfoMargin));
        // No part of a line broke: 3 lines (MOCK, `VCP 215 ·`, Precip), not 4.
        final line = 2 * kInfoFontSize * kInfoLineHeight;
        expect(topLeft.height, lessThan(4 * line + 2 * kInfoPadding));
      },
    );

    test('compactScanTimes: the local time without a zone, and the date', () {
      expect(compactScanTimes(0, localZone: est), ['7:00:00 PM', '1969-12-31']);
      expect(compactScanTimes(1765382143, localZone: est), [
        '10:55:43 AM',
        '2025-12-10',
      ]);
    });

    testWidgets('the status stacks above the product block when crowded', (
      tester,
    ) async {
      const status = SizedBox(key: Key('status'), width: 200, height: 30);
      const product = Key('productBlock');
      await tester.pumpWidget(
        scaled(overlay(mockFrame(), baseConfig, bottomRight: status), 1),
      );
      var statusBox = tester.getRect(find.byKey(const Key('status')));
      var productBox = tester.getRect(find.byKey(product));
      expect(statusBox.bottom, productBox.bottom, reason: 'side by side');
      expect(productBox.right, lessThanOrEqualTo(statusBox.left));

      await tester.pumpWidget(
        scaled(
          overlay(mockFrame(), baseConfig, bottomRight: status, width: 380),
          2,
        ),
      );
      statusBox = tester.getRect(find.byKey(const Key('status')));
      productBox = tester.getRect(find.byKey(product));
      final screen = tester.getRect(find.byType(RadarInfoOverlay));
      expect(statusBox.bottom, productBox.top - kInfoMargin, reason: 'above');
      expect(statusBox.right, screen.right - kInfoMargin);
      expect(productBox.left, screen.left + kInfoMargin);
      expect(productBox.bottom, screen.bottom - kInfoMargin);
      // `max 95 dBZ` kept whole: two lines, `BR 0.5° ·` and the maximum.
      final line = 2 * kInfoFontSize * kInfoLineHeight;
      expect(productBox.height, lessThan(3 * line + 2 * kInfoPadding));
    });

    testWidgets('both times while they fit', (tester) async {
      await tester.pumpWidget(
        scaled(overlay(mockFrame(), baseConfig, width: 1000), 2),
      );
      expect(find.text(fakeTimes(TimeDisplay.both)), findsOneWidget);
      await tester.pumpWidget(
        scaled(overlay(mockFrame(), baseConfig, width: 440), 1),
      );
      expect(find.text(fakeTimes(TimeDisplay.both)), findsOneWidget);
    });

    testWidgets('a chosen UTC-only display is kept', (tester) async {
      await tester.pumpWidget(
        scaled(
          overlay(
            mockFrame(),
            baseConfig.copyWith(time: TimeDisplay.utc),
            width: 300,
          ),
          2,
        ),
      );
      expect(find.text(fakeTimes(TimeDisplay.utc)), findsOneWidget);
    });

    test('topBlocksCrowded measures the site at its narrowest', () {
      const left = ['KTBW', 'VCP 212 · Precip'];
      const right = ['VT 15:55:43Z  10:55:43 AM EST'];
      expect(topBlocksCrowded(left: left, right: right, width: 1000), isFalse);
      expect(
        topBlocksCrowded(
          left: left,
          right: right,
          width: 1000,
          textScaler: const TextScaler.linear(3),
        ),
        isTrue,
      );
    });
  });

  testWidgets('puts each block in its corner', (tester) async {
    await tester.pumpWidget(overlay(mockFrame(), baseConfig));
    final screen = tester.getRect(find.byType(RadarInfoOverlay));
    final topLeft = boxOf(tester, wrapped('MOCK\nVCP 215 · Precip'));
    final topRight = boxOf(tester, fakeTimes(TimeDisplay.both));
    final bottomLeft = boxOf(
      tester,
      InfoBlock.breakOnlyAtSeparators('BR 0.5° · max 95 dBZ'),
    );
    expect(
      topLeft.topLeft,
      screen.topLeft + const Offset(kInfoMargin, kInfoMargin),
    );
    expect(
      topRight.topRight,
      screen.topRight + const Offset(-kInfoMargin, kInfoMargin),
    );
    expect(
      bottomLeft.bottomLeft,
      screen.bottomLeft + const Offset(kInfoMargin, -kInfoMargin),
    );

    // The legend sits under the site block, with the units above the bar.
    final legend = tester.getRect(find.byType(RadarLegend));
    expect(legend.left, topLeft.left);
    expect(legend.top, topLeft.bottom + kInfoMargin);
    expect(find.text('DBZ'), findsOneWidget);
    // 40 % of 600 px is over the 200 px maximum.
    const line = kInfoFontSize * kInfoLineHeight;
    final bar = tester.getSize(
      find.descendant(
        of: find.byType(RadarLegend),
        matching: find.byType(CustomPaint),
      ),
    );
    expect(bar.height, kLegendBarMaxHeight + line / 2);

    final call = annotator.calls.single;
    expect((call.offset, call.abbrev, call.siteIcao), (-5 * 3600, 'EST', null));
    expect(call.palette, isNotNull, reason: 'the legend needs the palette');
  });

  group('SAILS', () {
    Widget sails(
      double width, {
      required FrameCut cut,
      int sailsIndex = 0,
      int reserve = 0,
      bool show = true,
    }) => Directionality(
      textDirection: TextDirection.ltr,
      child: Align(
        alignment: Alignment.topLeft,
        child: SizedBox(
          width: width,
          height: 400,
          child: RadarInfoOverlay(
            frame: mockFrame(),
            config: baseConfig.copyWith(showSails: show),
            annotate: annotator.call,
            localZone: est,
            cut: cut,
            sailsIndex: sailsIndex,
            reserveSailsIndex: reserve,
            bottomRight: const SizedBox(
              key: Key('nextUpdate'),
              width: 140,
              height: 30,
            ),
          ),
        ),
      ),
    );
    final product = find.byKey(const Key('productBlock'));
    String text(WidgetTester tester) => tester
        .widgetList<Text>(
          find.descendant(of: product, matching: find.byType(Text)),
        )
        .last
        .data!;

    testWidgets('a repeat is labelled at the end; others are not', (
      tester,
    ) async {
      await tester.pumpWidget(
        sails(800, cut: FrameCut.supplemental, sailsIndex: 1, reserve: 1),
      );
      expect(
        text(tester),
        InfoBlock.breakOnlyAtSeparators('BR 0.5° · max 95 dBZ · SAILS'),
      );
      await tester.pumpWidget(
        sails(800, cut: FrameCut.supplemental, sailsIndex: 2, reserve: 2),
      );
      expect(
        text(tester),
        InfoBlock.breakOnlyAtSeparators('BR 0.5° · max 95 dBZ · SAILS 2'),
      );
      for (final cut in [FrameCut.base, FrameCut.unknown]) {
        await tester.pumpWidget(sails(800, cut: cut, reserve: 1));
        expect(
          text(tester),
          InfoBlock.breakOnlyAtSeparators('BR 0.5° · max 95 dBZ'),
        );
      }
    });

    testWidgets('off (the default): no label, nothing reserved', (
      tester,
    ) async {
      await tester.pumpWidget(sails(800, cut: FrameCut.base, show: false));
      final plain = tester.getRect(product);
      await tester.pumpWidget(
        sails(
          800,
          cut: FrameCut.supplemental,
          sailsIndex: 1,
          reserve: 1,
          show: false,
        ),
      );
      expect(
        text(tester),
        InfoBlock.breakOnlyAtSeparators('BR 0.5° · max 95 dBZ'),
      );
      expect(tester.getRect(product), plain);
      expect(annotator.calls.last.config.showSails, isFalse);
      expect(
        annotator.calls.where((c) => c.config.showSails).length,
        0,
        reason: 'no reserve line annotated',
      );
    });

    for (final width in [800.0, 330.0]) {
      testWidgets(
        'the product box keeps its place and size across frames ($width wide)',
        (tester) async {
          await tester.pumpWidget(sails(width, cut: FrameCut.base, reserve: 1));
          final base = tester.getRect(product);
          await tester.pumpWidget(
            sails(width, cut: FrameCut.supplemental, sailsIndex: 1, reserve: 1),
          );
          final repeat = tester.getRect(product);
          expect(repeat, base);
          // Clear of the bottom-right block, wrapping if need be.
          final right = tester.getRect(find.byKey(const Key('nextUpdate')));
          expect(repeat.right, lessThanOrEqualTo(right.left - kInfoMargin));
          if (width < 400) {
            const line = kInfoFontSize * kInfoLineHeight;
            expect(repeat.height, greaterThan(2 * line), reason: 'wrapped');
          }
          // Without a repeat in the loop, nothing is reserved.
          if (width < 400) return;
          await tester.pumpWidget(sails(width, cut: FrameCut.base));
          expect(tester.getRect(product).width, lessThan(base.width));
        },
      );
    }
  });

  testWidgets('recomputes only when the frame, config or site changes', (
    tester,
  ) async {
    final frame = mockFrame();
    await tester.pumpWidget(overlay(frame, baseConfig));
    await tester.pumpWidget(overlay(frame, baseConfig));
    expect(annotator.calls, hasLength(1));

    await tester.pumpWidget(
      overlay(frame, baseConfig.copyWith(showLegend: false)),
    );
    expect(annotator.calls, hasLength(2));
    expect(
      annotator.calls.last.palette,
      isNull,
      reason: 'no palette copy without a legend',
    );
    expect(find.byType(RadarLegend), findsNothing);

    await tester.pumpWidget(
      overlay(frame, baseConfig.copyWith(showLegend: false), siteIcao: 'TJUA'),
    );
    expect(find.text(wrapped('TJUA\nVCP 215 · Precip')), findsOneWidget);
    await tester.pumpWidget(
      overlay(
        mockFrame(scanEpoch: 300),
        baseConfig.copyWith(showLegend: false),
        siteIcao: 'TJUA',
      ),
    );
    expect(annotator.calls, hasLength(4));
  });

  testWidgets('hidden blocks leave their corners empty', (tester) async {
    await tester.pumpWidget(
      overlay(
        mockFrame(),
        baseConfig.copyWith(
          showSite: false,
          showTimes: false,
          showLegend: false,
        ),
      ),
    );
    expect(find.byType(InfoBox), findsOneWidget);
    expect(
      find.text(InfoBlock.breakOnlyAtSeparators('BR 0.5° · max 95 dBZ')),
      findsOneWidget,
    );
  });

  test('text is never underlined (no Material above on the car display)', () {
    expect(infoTextStyle.decoration, TextDecoration.none);
  });

  testWidgets('insets move every block inside the visible area', (
    tester,
  ) async {
    await tester.pumpWidget(
      overlay(
        mockFrame(),
        baseConfig,
        insets: const EdgeInsets.fromLTRB(100, 30, 40, 10),
      ),
    );
    final topLeft = boxOf(tester, wrapped('MOCK\nVCP 215 · Precip'));
    final topRight = boxOf(tester, fakeTimes(TimeDisplay.both));
    final bottomLeft = boxOf(
      tester,
      InfoBlock.breakOnlyAtSeparators('BR 0.5° · max 95 dBZ'),
    );
    expect(topLeft.topLeft, const Offset(100 + kInfoMargin, 30 + kInfoMargin));
    expect(
      topRight.topRight,
      const Offset(800 - 40 - kInfoMargin, 30 + kInfoMargin),
    );
    expect(
      bottomLeft.bottomLeft,
      const Offset(100 + kInfoMargin, 600 - 10 - kInfoMargin),
    );
    expect(tester.getRect(find.byType(RadarLegend)).left, 100 + kInfoMargin);
  });

  group('compact HUD', () {
    final compact = baseConfig.copyWith(
      showSite: false,
      showTimes: false,
      showProduct: false,
    );

    test('is chosen by hiding the site and product blocks', () {
      expect(compact.compactHud, isTrue);
      expect(baseConfig.compactHud, isFalse);
      expect(baseConfig.copyWith(showSite: false).compactHud, isFalse);
    });

    testWidgets('the legend at the left edge, the status at the bottom right', (
      tester,
    ) async {
      // A card in the top-left corner insets the whole left edge.
      await tester.pumpWidget(
        overlay(
          mockFrame(),
          compact,
          insets: const EdgeInsets.fromLTRB(400, 30, 60, 10),
          bottomRight: const SizedBox(
            key: Key('status'),
            width: 50,
            height: 20,
          ),
        ),
      );
      expect(
        find.byType(InfoBlock),
        findsNothing,
        reason: 'no corner text blocks',
      );
      final legend = tester.getRect(find.byType(RadarLegend));
      expect(legend.left, kInfoMargin, reason: 'not the inset left edge');
      expect(legend.bottom, 600 - 10 - kInfoMargin);
      // 600 − 170 is over the 160 px maximum.
      const line = kInfoFontSize * kInfoLineHeight;
      final bar = tester.getSize(
        find.descendant(
          of: find.byType(RadarLegend),
          matching: find.byType(CustomPaint),
        ),
      );
      expect(bar.height, kCompactLegendBarMaxHeight + line / 2);
      final status = tester.getRect(find.byKey(const Key('status')));
      expect(
        status.bottomRight,
        const Offset(800 - 60 - kInfoMargin, 600 - 10 - kInfoMargin),
      );
    });

    testWidgets('a short view: the bar keeps clear of the top', (tester) async {
      await tester.pumpWidget(
        Directionality(
          textDirection: TextDirection.ltr,
          child: Center(
            child: SizedBox(
              width: 800,
              height: 300,
              child: RadarInfoOverlay(
                frame: mockFrame(),
                config: compact,
                annotate: annotator.call,
                localZone: est,
              ),
            ),
          ),
        ),
      );
      const line = kInfoFontSize * kInfoLineHeight;
      final bar = tester.getSize(
        find.descendant(
          of: find.byType(RadarLegend),
          matching: find.byType(CustomPaint),
        ),
      );
      expect(bar.height, 300 - kCompactLegendTopClearance + line / 2);
    });
  });

  test('scanClock', () {
    // 2026-11-17 19:18 UTC; EST is UTC−5.
    const epoch = 1794946680 - 3600;
    expect(scanClock(epoch, TimeDisplay.local, localZone: est), '2:18 PM');
    expect(scanClock(epoch, TimeDisplay.utc, localZone: est), '19:18Z');
    expect(
      scanClock(epoch, TimeDisplay.both, localZone: est),
      '2:18 PM · 19:18Z',
    );
    expect(
      scanClock(epoch - 14 * 3600, TimeDisplay.local, localZone: est),
      '12:18 AM',
    );
    expect(
      scanClock(epoch - 2 * 3600, TimeDisplay.local, localZone: est),
      '12:18 PM',
    );
  });

  group('NextUpdateLine', () {
    late StreamController<LiveUpdate> updates;
    late LiveRadarController controller;

    setUp(() {
      updates = StreamController<LiveUpdate>();
      controller = LiveRadarController(updates.stream, label: 'KTBW N0Q');
    });
    tearDown(() => controller.dispose());

    LiveUpdate update({
      required int nextCheck,
      bool offline = false,
      String? error,
      bool frames = true,
    }) => LiveUpdate(
      noFrames: false,
      site: 'KTBW',
      product: 'N0Q',
      frames: [
        if (frames)
          LiveFrameInfo(
            path: '/cache/f0.sn',
            scanTimeEpoch: 0,
            seq: 0,
            cut: FrameCut.unknown,
            sailsIndex: 0,
          ),
      ],
      newFrames: 0,
      nextCheckEpoch: nextCheck,
      transport: 'HTTPS',
      transportFallback: false,
      offline: offline,
      error: error,
    );

    Future<void> send(WidgetTester tester, LiveUpdate u) async {
      updates.add(u);
      await tester.pump();
      await tester.pump();
    }

    Widget host() => Directionality(
      textDirection: TextDirection.ltr,
      child: Center(child: NextUpdateLine(controller: controller)),
    );

    testWidgets('counts down every second, then checks', (tester) async {
      await tester.pumpWidget(host());
      expect(find.text('KTBW N0Q · loading…'), findsOneWidget);

      final now = clock.now().millisecondsSinceEpoch ~/ 1000;
      await send(tester, update(nextCheck: now + 143));
      expect(find.text('Next update 02:23'), findsOneWidget);
      await tester.pump(const Duration(seconds: 1));
      expect(find.text('Next update 02:22'), findsOneWidget);
      await tester.pump(const Duration(seconds: 142));
      expect(find.text('Checking…'), findsOneWidget);
    });

    testWidgets(
      'shows a failure under the countdown, or alone without frames',
      (tester) async {
        await tester.pumpWidget(host());
        final now = clock.now().millisecondsSinceEpoch ~/ 1000;
        await send(tester, update(nextCheck: now + 60, offline: true));
        expect(find.text('Next update 01:00'), findsOneWidget);
        expect(
          find.text(
            "Couldn't reach the radar server. Showing saved scans.  Details",
          ),
          findsOneWidget,
        );

        await send(
          tester,
          update(nextCheck: now + 60, frames: false, error: 'LIST: refused'),
        );
        expect(find.textContaining('Next update'), findsNothing);
        final text = tester.widget<Text>(
          find.text("Couldn't load KTBW N0Q.  Details"),
        );
        expect(text.style?.color, kInfoErrorColor);
      },
    );

    testWidgets('compact: the scan clock on one line, no countdown', (
      tester,
    ) async {
      final config = ValueNotifier(
        baseConfig.copyWith(
          showSite: false,
          showTimes: false,
          showProduct: false,
          time: TimeDisplay.local,
        ),
      );
      await tester.pumpWidget(
        Directionality(
          textDirection: TextDirection.ltr,
          child: Center(
            child: NextUpdateLine(
              controller: controller,
              config: config,
              localZone: est,
            ),
          ),
        ),
      );
      final now = clock.now().millisecondsSinceEpoch ~/ 1000;
      // Without the time block (the car, whose card has the newest scan's
      // time): nothing on the newest scan, unless offline.
      await send(tester, update(nextCheck: now + 60));
      expect(find.byKey(const Key('compactStatus')), findsNothing);
      await send(tester, update(nextCheck: now + 60, offline: true));
      expect(find.text('offline'), findsOneWidget);
      // With it, the clock. Scan time 0: 00:00 UTC, 7:00 PM EST.
      config.value = config.value.copyWith(showTimes: true);
      await tester.pump();
      expect(find.text('7:00 PM · offline'), findsOneWidget);
      await send(tester, update(nextCheck: now + 60));
      expect(find.text('7:00 PM'), findsOneWidget);
      await send(tester, update(nextCheck: now + 60, offline: true));
      config.value = config.value.copyWith(showSite: true);
      await tester.pump();
      expect(find.text('Next update 01:00'), findsOneWidget);
      expect(
        find.textContaining("Couldn't reach the radar server."),
        findsOneWidget,
      );
    });

    test('countdown format', () {
      expect(countdown(143), '02:23');
      expect(countdown(5), '00:05');
      expect(countdown(3600), '60:00');
    });
  });

  group('RadarInfoShortcuts', () {
    testWidgets('T cycles the time display and L toggles the legend', (
      tester,
    ) async {
      final config = ValueNotifier(baseConfig);
      await tester.pumpWidget(
        Directionality(
          textDirection: TextDirection.ltr,
          child: RadarInfoShortcuts(
            config: config,
            child: ValueListenableBuilder(
              valueListenable: config,
              builder: (context, c, _) => SizedBox(
                width: 800,
                height: 600,
                child: RadarInfoOverlay(
                  frame: mockFrame(),
                  config: c,
                  annotate: annotator.call,
                  localZone: est,
                ),
              ),
            ),
          ),
        ),
      );
      expect(find.text(fakeTimes(TimeDisplay.both)), findsOneWidget);

      for (final expected in [
        TimeDisplay.utc,
        TimeDisplay.local,
        TimeDisplay.both,
      ]) {
        await tester.sendKeyEvent(LogicalKeyboardKey.keyT);
        await tester.pump();
        expect(config.value.time, expected);
        expect(find.text(fakeTimes(expected)), findsOneWidget);
      }

      await tester.sendKeyEvent(LogicalKeyboardKey.keyL);
      await tester.pump();
      expect(config.value.showLegend, isFalse);
      expect(find.byType(RadarLegend), findsNothing);
      await tester.sendKeyEvent(LogicalKeyboardKey.keyL);
      await tester.pump();
      expect(find.byType(RadarLegend), findsOneWidget);

      await tester.sendKeyEvent(LogicalKeyboardKey.keyX);
      expect(config.value, baseConfig, reason: 'other keys are ignored');

      // The browser's: Ctrl+L and Cmd+L go to the address bar.
      for (final modifier in [
        LogicalKeyboardKey.controlLeft,
        LogicalKeyboardKey.metaLeft,
        LogicalKeyboardKey.altLeft,
      ]) {
        await tester.sendKeyDownEvent(modifier);
        final handled = await tester.sendKeyEvent(LogicalKeyboardKey.keyL);
        await tester.sendKeyUpEvent(modifier);
        expect(handled, isFalse);
        expect(config.value, baseConfig, reason: modifier.debugName);
      }
    });

    test('legend labels are evenly spaced from zero', () {
      final legend = Legend(
        units: 'KT',
        firstLevel: 2,
        lastLevel: 255,
        ticks: [
          for (var i = 0; i < 7; i++)
            LegendTick(level: 10 + 10 * i, label: '${(i - 4) * 10}'),
        ],
        categories: const [],
      );
      // Ticks 8 px apart, labels need 16.25 px: every third, through 0.
      expect(labelStride(legend, (level) => -0.8 * level, 16.25), (3, 4));
      expect(labelStride(legend, (level) => -2.0 * level, 16.25), (1, 4));
    });

    test('TIME_DISPLAY values', () {
      expect(parseTimeDisplay('UTC'), TimeDisplay.utc);
      expect(parseTimeDisplay('local'), TimeDisplay.local);
      expect(parseTimeDisplay('both'), TimeDisplay.both);
      expect(parseTimeDisplay('bogus'), TimeDisplay.both);
      expect(baseConfig.withNextTimeDisplay().time, TimeDisplay.utc);
    });
  });

  test(
    'zone names are shortened; unknown long ones fall back to the offset',
    () {
      for (final (name, short) in [
        ('Eastern Standard Time', 'EST'),
        ('Central Daylight Time', 'CDT'),
        ('Hawaii-Aleutian Standard Time', 'HST'),
        ('Central European Summer Time', 'CEST'),
        ('Coordinated Universal Time', 'UTC'),
        ('EST', 'EST'),
        ('AKDT', 'AKDT'),
        ('UTC', 'UTC'),
        ('GMT-5', ''),
        ('GMT+05:30', ''),
        ('Some Unlisted Standard Time', ''),
        ('', ''),
      ]) {
        expect(shortZoneName(name), short, reason: name);
      }
    },
  );
}
