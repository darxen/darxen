import 'dart:async';

import 'package:darxen/src/rust/api/annotation.dart';
import 'package:darxen/src/rust/api/live.dart';
import 'package:darxen/widgets/live_radar.dart';
import 'package:darxen/widgets/loop_control_bar.dart';
import 'package:darxen/widgets/radar_info_overlay.dart';
import 'package:darxen/widgets/radar_loop.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'radar_loop_player_test.dart' show FakePreloader, testDurations, window;

/// Eastern Standard Time, whatever the machine's zone.
(int, String) est(int epochSeconds) => (-5 * 3600, 'EST');

AnnotationConfig configFor(TimeDisplay time) => AnnotationConfig(
  time: time,
  velocityUnits: VelocityUnits.knots,
  showSite: true,
  showTimes: true,
  showProduct: true,
  showLegend: true,
  showSails: false,
);

void main() {
  late ValueNotifier<AnnotationConfig> config;

  setUp(() => config = ValueNotifier(configFor(TimeDisplay.utc)));

  RadarLoopPlayer playerFor(LoopSource source) {
    final player = RadarLoopPlayer(
      source: source,
      preloader: FakePreloader(),
      durations: testDurations,
    );
    addTearDown(player.dispose);
    return player;
  }

  Future<void> pumpBar(
    WidgetTester tester,
    RadarLoopPlayer player, {
    double width = 900,
  }) async {
    tester.view.physicalSize = Size(width, 600);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: Column(
            children: [
              const Expanded(child: SizedBox.expand()),
              LoopControlBar(player: player, config: config, zoneAt: est),
            ],
          ),
        ),
      ),
    );
  }

  /// Centre of slot [i] on the track.
  Offset slotCentre(WidgetTester tester, RadarLoopPlayer player, int i) {
    final track = tester.getRect(find.byKey(LoopTimeline.trackKey));
    return Offset(
      track.left + (i + 0.5) * track.width / player.length,
      track.center.dy,
    );
  }

  testWidgets('transport buttons play, pause and step', (tester) async {
    final player = playerFor(StaticLoopSource(window(0, 5)));
    await pumpBar(tester, player);
    expect(tester.getSize(find.byType(LoopControlBar)).height, kLoopBarHeight);

    await tester.tap(find.byTooltip('Play (Space)'));
    await tester.pump();
    expect(player.playing, isTrue);
    expect(find.byTooltip('Pause (Space)'), findsOneWidget);
    await tester.tap(find.byTooltip('Pause (Space)'));
    await tester.pump();
    expect(player.playing, isFalse);

    await tester.tap(find.byTooltip('Oldest (Home)'));
    expect(player.index, 0);
    await tester.pump(); // the buttons follow the position
    await tester.tap(find.byTooltip('Step forward (→)'));
    expect(player.index, 1);
    player.play();
    await tester.pump();
    await tester.tap(find.byTooltip('Step back (←)'));
    expect(
      (player.playing, player.index),
      (false, 0),
      reason: 'stepping pauses',
    );
    await tester.tap(find.byTooltip('Newest (End)'));
    expect(player.index, 5);
  });

  testWidgets('a step moves the timeline and builds no control again', (
    tester,
  ) async {
    final player = playerFor(StaticLoopSource(window(0, 5)));
    await pumpBar(tester, player);
    player.seek(1);
    await tester.pump();
    final semantics = find.descendant(
      of: find.byType(LoopTimeline),
      matching: find.byWidgetPredicate(
        (w) => w is Semantics && w.properties.label == 'Loop frame',
      ),
    );
    List<Widget> controls() => [
      ...tester.widgetList(find.byType(IconButton)),
      ...tester.widgetList(find.byType(SpeedMenu)),
      ...tester.widgetList(find.byType(FrameCountMenu)),
    ];
    final before = controls();
    expect(before, hasLength(7));
    player.step(1);
    await tester.pump();
    expect(controls(), [for (final w in before) same(w)]);
    expect(
      tester.widget<Semantics>(semantics).properties.value,
      startsWith('frame 3 of 6'),
    );

    // At the end, the forward buttons are disabled.
    player.last();
    await tester.pump();
    expect(controls(), isNot([for (final w in before) same(w)]));
  });

  testWidgets('dragging across the timeline scrubs slot by slot', (
    tester,
  ) async {
    final player = playerFor(StaticLoopSource(window(0, 5)));
    await pumpBar(tester, player);
    player.play();
    await tester.pump();

    final gesture = await tester.startGesture(slotCentre(tester, player, 1));
    expect(
      (player.playing, player.index),
      (false, 1),
      reason: 'a press pauses and selects',
    );
    final visited = <int>[player.index];
    for (final i in [2, 3, 4, 3]) {
      await gesture.moveTo(slotCentre(tester, player, i));
      visited.add(player.index);
    }
    await gesture.up();
    expect(visited, [1, 2, 3, 4, 3]);
    expect(player.playing, isFalse, reason: 'releasing stays paused');
  });

  testWidgets('trim handles snap to slot edges; double-tap opens one', (
    tester,
  ) async {
    final player = playerFor(StaticLoopSource(window(0, 5)));
    await pumpBar(tester, player);
    final track = tester.getRect(find.byKey(LoopTimeline.trackKey));
    final slot = track.width / 6;

    // Start handle from the left edge to just past the edge of slot 2.
    final start = tester.getCenter(find.byKey(const Key('trimStart')));
    await tester.dragFrom(start, Offset(2 * slot + 7, 0));
    await tester.pump();
    expect(player.trimStart, 'f2');
    expect(player.rangeStartIndex, 2);

    // End handle from the right edge back to the end of slot 3.
    final end = tester.getCenter(find.byKey(const Key('trimEnd')));
    await tester.dragFrom(end, Offset(-2 * slot - 5, 0));
    await tester.pump();
    expect(player.trimEnd, 'f3');
    expect(find.text('1:00 PM'), findsNothing);

    // The handle moved with the range; double-tap it to open the start.
    final moved = tester.getCenter(find.byKey(const Key('trimStart')));
    expect(moved.dx, closeTo(track.left + 2 * slot, 1));
    await tester.tap(find.byKey(const Key('trimStart')));
    await tester.pump(const Duration(milliseconds: 50));
    await tester.tap(find.byKey(const Key('trimStart')));
    await tester.pumpAndSettle();
    expect(player.trimStart, isNull);
    expect(player.trimEnd, 'f3');
  });

  testWidgets('speed and frame-count menus', (tester) async {
    final source = StaticLoopSource(window(0, 9), frameCount: 6);
    final player = playerFor(source);
    await pumpBar(tester, player);

    await tester.tap(find.text('1×'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('2×').last);
    await tester.pumpAndSettle();
    expect(player.speed, 2);

    // 6 frames five minutes apart: 25 minutes.
    await tester.tap(find.text('6 frames · 25 min'));
    await tester.pumpAndSettle();
    PopupMenuItem<int> item(int n) => tester.widget<PopupMenuItem<int>>(
      find.widgetWithText(PopupMenuItem<int>, '$n frames'),
    );
    expect(item(6).enabled, isTrue);
    expect(
      item(12).enabled,
      isFalse,
      reason: 'the directory has only 10 files',
    );
    await tester.tap(find.text('6 frames').last);
    await tester.pumpAndSettle();
    expect(player.frameCount, 6);

    source.setFrameCount(10);
    await tester.pump();
    expect(find.text('10 frames · 45 min'), findsOneWidget);
  });

  testWidgets('the LIVE badge follows the newest scan', (tester) async {
    final updates = StreamController<LiveUpdate>();
    final controller = LiveRadarController(updates.stream);
    addTearDown(controller.dispose);
    updates.add(
      LiveUpdate(
        noFrames: false,
        site: 'KTBW',
        product: 'N0Q',
        frames: window(0, 3),
        newFrames: 0,
        nextCheckEpoch: 0,
        transport: 'HTTPS',
        transportFallback: false,
        offline: false,
      ),
    );
    await tester.pump();
    final player = playerFor(controller);
    await pumpBar(tester, player);

    Color badge() => tester.widget<Text>(find.text('LIVE')).style!.color!;
    expect(badge(), LiveBadge.liveColor);
    player.step(-1);
    await tester.pump();
    expect(badge(), LiveBadge.idleColor);
    player.setTrimEnd(2);
    player.play();
    await tester.pump();

    await tester.tap(find.text('LIVE'));
    await tester.pump();
    expect((player.playing, player.trimEnd, player.index), (false, null, 3));
    expect(badge(), LiveBadge.liveColor);
  });

  testWidgets("the LIVE badge's tooltip says when FTP stands in for HTTPS", (
    tester,
  ) async {
    final updates = StreamController<LiveUpdate>();
    final controller = LiveRadarController(updates.stream);
    addTearDown(controller.dispose);
    LiveUpdate update({required bool fallback}) => LiveUpdate(
      noFrames: false,
      site: 'KTBW',
      product: 'N0Q',
      frames: window(0, 3),
      newFrames: 0,
      nextCheckEpoch: 0,
      transport: fallback ? 'FTP' : 'HTTPS',
      transportFallback: fallback,
      offline: false,
    );
    updates.add(update(fallback: false));
    await tester.pump();
    await pumpBar(tester, playerFor(controller));
    String tooltip() => tester
        .widget<Tooltip>(
          find.ancestor(of: find.text('LIVE'), matching: find.byType(Tooltip)),
        )
        .message!;
    expect(
      tooltip(),
      'Show the newest scan and follow new ones',
      reason: 'nothing different while healthy',
    );
    updates.add(update(fallback: true));
    await tester.pump();
    await tester.pump();
    expect(
      tooltip(),
      'Show the newest scan and follow new ones\nvia FTP (HTTPS unavailable)',
    );
  });

  testWidgets('directory sources have no LIVE badge', (tester) async {
    await pumpBar(tester, playerFor(StaticLoopSource(window(0, 3))));
    expect(find.text('LIVE'), findsNothing);
  });

  testWidgets('hovering a slot shows its scan time in each time format', (
    tester,
  ) async {
    final player = playerFor(StaticLoopSource(window(0, 3)));
    await pumpBar(tester, player);
    final mouse = await tester.createGesture(kind: PointerDeviceKind.mouse);
    addTearDown(mouse.removePointer);
    await mouse.addPointer(location: Offset.zero);
    await mouse.moveTo(slotCentre(tester, player, 2));
    await tester.pump();

    String hover() => tester
        .widget<Text>(
          find.descendant(
            of: find.byKey(const Key('hoverTime')),
            matching: find.byType(Text),
          ),
        )
        .data!;
    // f2: 1794931200 + 600 = 2026-11-18 16:10:00Z.
    expect(hover(), '16:10:00Z');
    expect(find.text('16:00Z'), findsOneWidget, reason: 'oldest label');
    expect(find.text('16:15Z'), findsOneWidget, reason: 'newest label');

    config.value = configFor(TimeDisplay.local);
    await tester.pump();
    expect(hover(), '11:10:00 AM EST');
    expect(find.text('11:00 AM'), findsOneWidget);

    config.value = configFor(TimeDisplay.both);
    await tester.pump();
    expect(hover(), '16:10:00Z  11:10:00 AM EST');
    expect(
      find.text('16:00Z'),
      findsOneWidget,
      reason: 'both: UTC at the ends',
    );

    await mouse.moveTo(const Offset(5, 5));
    await tester.pump();
    expect(find.byKey(const Key('hoverTime')), findsNothing);
  });

  testWidgets(
    'with showSails, SAILS repeats get a dot under their slot and say so on hover',
    (tester) async {
      config.value = config.value.copyWith(showSails: true);
      // f0 base, f1 SAILS, f2 base, f3 SAILS 2.
      final frames = [
        for (final (i, f) in window(0, 3).indexed)
          LiveFrameInfo(
            path: f.path,
            scanTimeEpoch: f.scanTimeEpoch,
            seq: f.seq,
            cut: i.isOdd ? FrameCut.supplemental : FrameCut.base,
            sailsIndex: i == 1 ? 1 : (i == 3 ? 2 : 0),
          ),
      ];
      final player = playerFor(StaticLoopSource(frames));
      await pumpBar(tester, player);
      final track = find.byKey(LoopTimeline.trackKey);
      final slot = tester.getSize(track).width / 4;
      const dotY = 37.0; // 6 below the track centre
      expect(
        track,
        paints
          ..circle(x: 1.5 * slot, y: dotY, radius: 1.5)
          ..circle(x: 3.5 * slot, y: dotY, radius: 1.5),
      );
      // The two dots and the playhead knob: none under the base slots.
      expect(track, paintsExactlyCountTimes(#drawCircle, 3));

      final mouse = await tester.createGesture(kind: PointerDeviceKind.mouse);
      addTearDown(mouse.removePointer);
      await mouse.addPointer(location: Offset.zero);
      String hover() => tester
          .widget<Text>(
            find.descendant(
              of: find.byKey(const Key('hoverTime')),
              matching: find.byType(Text),
            ),
          )
          .data!;
      await mouse.moveTo(slotCentre(tester, player, 1));
      await tester.pump();
      expect(hover(), 'SAILS cut · 16:05:00Z');
      await mouse.moveTo(slotCentre(tester, player, 3));
      await tester.pump();
      expect(hover(), 'SAILS 2 cut · 16:15:00Z');
      await mouse.moveTo(slotCentre(tester, player, 2));
      await tester.pump();
      expect(hover(), '16:10:00Z');

      // Off (the default): no dots, and the hover gives the time alone.
      config.value = config.value.copyWith(showSails: false);
      await tester.pump();
      expect(
        track,
        paintsExactlyCountTimes(#drawCircle, 1),
        reason: 'the knob',
      );
      await mouse.moveTo(slotCentre(tester, player, 1));
      await tester.pump();
      expect(hover(), '16:05:00Z');
    },
  );

  IconButton button(WidgetTester tester, String tooltip) =>
      tester.widget<IconButton>(
        find.widgetWithIcon(
          IconButton,
          {
            'Oldest (Home)': Icons.first_page,
            'Step back (←)': Icons.chevron_left,
            'Play (Space)': Icons.play_arrow,
            'Step forward (→)': Icons.chevron_right,
            'Newest (End)': Icons.last_page,
          }[tooltip]!,
        ),
      );

  bool enabled(WidgetTester tester, String tooltip) =>
      button(tester, tooltip).onPressed != null;

  testWidgets(
    'one frame or none: the bar stays, with nothing to step or play',
    (tester) async {
      for (final frames in [window(0, 0), window(0, -1)]) {
        final player = playerFor(StaticLoopSource(frames));
        await pumpBar(tester, player);
        expect(
          tester.getSize(find.byType(LoopControlBar)).height,
          kLoopBarHeight,
          reason: '${frames.length} frames',
        );
        expect(find.byKey(LoopTimeline.trackKey), findsNothing);
        expect(find.byKey(const Key('emptyTrack')), findsOneWidget);
        for (final b in [
          'Oldest (Home)',
          'Step back (←)',
          'Play (Space)',
          'Step forward (→)',
          'Newest (End)',
        ]) {
          expect(
            enabled(tester, b),
            isFalse,
            reason: '$b with ${frames.length} frames',
          );
        }
        expect(
          find.byType(FrameCountMenu),
          findsOneWidget,
          reason: 'more frames can still be asked for',
        );
      }
    },
  );

  testWidgets('the ends disable stepping past them', (tester) async {
    final player = playerFor(StaticLoopSource(window(0, 3)));
    await pumpBar(tester, player);
    // The newest frame is selected.
    expect(
      (enabled(tester, 'Step back (←)'), enabled(tester, 'Oldest (Home)')),
      (true, true),
    );
    expect(
      (enabled(tester, 'Step forward (→)'), enabled(tester, 'Newest (End)')),
      (false, false),
    );
    expect(enabled(tester, 'Play (Space)'), isTrue);
    player.first();
    await tester.pump();
    expect(
      (enabled(tester, 'Step back (←)'), enabled(tester, 'Oldest (Home)')),
      (false, false),
    );
    expect(
      (enabled(tester, 'Step forward (→)'), enabled(tester, 'Newest (End)')),
      (true, true),
    );
    player.step(1);
    await tester.pump();
    expect(
      enabled(tester, 'Step back (←)') && enabled(tester, 'Step forward (→)'),
      isTrue,
    );
  });

  testWidgets('narrow windows move the extra controls into a menu', (
    tester,
  ) async {
    final player = playerFor(StaticLoopSource(window(0, 5)));
    await pumpBar(tester, player, width: 400);
    expect(find.byTooltip('Oldest (Home)'), findsNothing);
    expect(find.byTooltip('Play (Space)'), findsOneWidget);
    expect(find.byKey(LoopTimeline.trackKey), findsOneWidget);
    expect(
      tester.getSize(find.byKey(LoopTimeline.trackKey)).width,
      greaterThanOrEqualTo(LoopTimeline.minTrackWidth),
    );

    await tester.tap(find.byTooltip('More'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Speed 4×'));
    await tester.pumpAndSettle();
    expect(player.speed, 4);
  });

  test('scan time formats', () {
    const t = 1794931200 + 600; // 16:10:00Z
    expect(formatScanTime(t, TimeDisplay.utc, zoneAt: est), '16:10:00Z');
    expect(formatScanClock(t, TimeDisplay.local, zoneAt: est), '11:10 AM');
    (int, String) noAbbrev(int _) => (-4 * 3600, '');
    expect(
      formatScanTime(t, TimeDisplay.local, zoneAt: noAbbrev),
      '12:10:00 PM UTC−4',
    );
    expect(
      formatScanTime(t - 16 * 3600, TimeDisplay.local, zoneAt: est),
      '7:10:00 PM EST',
    );
    expect(
      formatScanTime(t - 11 * 3600, TimeDisplay.local, zoneAt: est),
      '12:10:00 AM EST',
    );
    expect(formatSpan(58 * 60), '58 min');
    expect(formatSpan(185 * 60), '3 h 05 min');
  });
}
