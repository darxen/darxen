import 'dart:async';

import 'package:clock/clock.dart';
import 'package:darxen/src/rust/api/live.dart';
import 'package:darxen/widgets/live_radar.dart';
import 'package:darxen/widgets/radar_geometry.dart';
import 'package:darxen/widgets/radar_loop.dart';
import 'package:darxen/widgets/radar_source_controller.dart';
import 'package:darxen/widgets/radar_viewport.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';

import 'fake_catalog.dart';
import 'radar_loop_player_test.dart' show FakePreloader, testDurations, window;

/// Live sources without FFI: one update stream per opened URI.
class FakeSources {
  final streams = <String, StreamController<LiveUpdate>>{};
  final opened = <(String, int)>[];
  final disposed = <String>[];

  /// Whether each URI's watch was last paused or resumed.
  final paused = <String, bool>{};

  LiveRadarController open(String uri, int frameCount) {
    opened.add((uri, frameCount));
    final updates = streams[uri] = StreamController<LiveUpdate>();
    return LiveRadarController(
      updates.stream,
      label: liveSourceLabel(uri),
      frameCount: frameCount,
      onDispose: () => disposed.add(uri),
      onPaused: (p) => paused[uri] = p,
    );
  }

  /// `N0Q` at a WSR-88D becomes `TZL` at a TDWR, as `liveUriForSite` does.
  static String uriFor(String icao, String product) => icao.startsWith('T')
      ? 'live://$icao/TZL'
      : 'live://$icao/${product.isEmpty || product == 'TZL' ? 'N0Q' : product}';

  Future<void> send(
    WidgetTester tester,
    String uri,
    List<LiveFrameInfo> frames, {
    String? error,
    LiveErrorKind? errorKind,
    bool offline = false,
    bool listed = true,
    bool noFrames = false,
  }) async {
    streams[uri]!.add(
      LiveUpdate(
        noFrames: noFrames,
        site: liveSourceLabel(uri).split(' ').first,
        product: liveSourceLabel(uri).split(' ').last,
        frames: frames,
        newFrames: frames.length,
        // A listed update (the server was just checked) unless [listed] is
        // false: then a cache-only first update, as a new watch sends.
        listedAtEpoch: listed
            ? clock.now().millisecondsSinceEpoch ~/ 1000
            : null,
        nextCheckEpoch: 0,
        transport: 'HTTPS',
        transportFallback: false,
        offline: offline,
        error: error,
        errorKind: errorKind,
      ),
    );
    await tester.pump(); // delivers the update
    await tester.pump(); // rebuilds what it changed
  }
}

void main() {
  late FakeSources fakes;
  late RadarSourceController sources;

  setUp(() {
    fakes = FakeSources();
    sources = RadarSourceController(
      'live://KTBW/N0Q',
      open: fakes.open,
      uriForSite: FakeSources.uriFor,
      catalog: FakeCatalog(),
    );
  });
  tearDown(() => sources.dispose());

  testWidgets('the old source stays on screen until the new one has frames', (
    tester,
  ) async {
    await fakes.send(tester, 'live://KTBW/N0Q', window(0, 3));
    final ktbw = sources.active!;
    expect((sources.activeSite, sources.selectedSite), ('KTBW', 'KTBW'));

    sources.selectSite('ktlx');
    expect(fakes.opened.last, ('live://KTLX/N0Q', 12));
    expect(sources.active, same(ktbw), reason: 'nothing to show yet');
    expect((sources.switchingTo, sources.selectedSite), ('KTLX', 'KTLX'));

    await fakes.send(tester, 'live://KTLX/N0Q', []); // the empty cached window
    expect(sources.active, same(ktbw));
    expect(fakes.disposed, isEmpty);

    await fakes.send(tester, 'live://KTLX/N0Q', window(10, 13));
    expect(sources.active, isNot(same(ktbw)));
    expect(sources.activeSite, 'KTLX');
    expect(sources.switchingTo, isNull);
    expect(fakes.disposed, [
      'live://KTBW/N0Q',
    ], reason: 'the old watch stops once replaced');
  });

  testWidgets(
    'a TDWR gets the TDWR product, and the frame count carries over',
    (tester) async {
      await fakes.send(tester, 'live://KTBW/N0Q', window(0, 3));
      sources.active!.setFrameCount(20);
      sources.selectSite('TTPA');
      expect(fakes.opened.last, ('live://TTPA/TZL', 20));
      await fakes.send(tester, 'live://TTPA/TZL', window(0, 1));
      sources.selectSite('KTBW');
      expect(fakes.opened.last, ('live://KTBW/N0Q', 20));
    },
  );

  testWidgets('a new player keeps speed and play state; the trim is cleared', (
    tester,
  ) async {
    final preloader = FakePreloader();
    final old = RadarLoopPlayer(
      source: StaticLoopSource(window(0, 5)),
      preloader: preloader,
      durations: testDurations,
    );
    old
      ..faster()
      ..setTrimStart(1)
      ..play();
    final next = old.successor(StaticLoopSource(window(10, 15)));
    old.dispose();
    addTearDown(next.dispose);
    expect((next.speed, next.playing, next.isTrimmed), (2.0, true, false));
    expect(next.frames.first.path, 'f10');
    next.pause();
  });

  testWidgets('the status line says which site is loading, or why it failed', (
    tester,
  ) async {
    await fakes.send(tester, 'live://KTBW/N0Q', window(0, 3));
    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: SwitchStatusLine(
          controller: sources,
          child: const Text('next update'),
        ),
      ),
    );
    expect(find.text('next update'), findsOneWidget);

    sources.selectSite('KJAX');
    await tester.pump();
    expect(find.text('Switching to KJAX…'), findsOneWidget);

    await fakes.send(
      tester,
      'live://KJAX/N0Q',
      [],
      error: 'no such directory',
      offline: true,
    );
    expect(
      find.textContaining(
        "Couldn't reach the radar server. Check your connection.",
      ),
      findsOneWidget,
    );
    expect(sources.status?.error, isTrue);
    expect(sources.switchFailure?.detail, 'no such directory');
    expect(sources.activeSite, 'KTBW', reason: 'the old picture stays');
    expect(
      sources.selectedSite,
      'KJAX',
      reason: 'the failed site stays selected',
    );

    // Clicking the shown site again gives up on the switch.
    sources.selectSite('KTBW');
    await tester.pump();
    expect(find.text('next update'), findsOneWidget);
    expect(fakes.disposed, ['live://KJAX/N0Q']);

    // Another site switches again.
    sources.selectSite('KMLB');
    await fakes.send(tester, 'live://KMLB/N0Q', window(0, 2));
    expect(sources.activeSite, 'KMLB');
    expect(find.text('next update'), findsOneWidget);
  });

  testWidgets('switching from a file goes live; the sites toggle', (
    tester,
  ) async {
    final fromFile = RadarSourceController(
      'mock://',
      open: fakes.open,
      uriForSite: FakeSources.uriFor,
      catalog: FakeCatalog(),
    );
    addTearDown(fromFile.dispose);
    expect(
      (fromFile.active, fromFile.filePath, fromFile.selectedSite),
      (null, 'mock://', null),
    );
    fromFile.selectSite('KTLX');
    await fakes.send(tester, 'live://KTLX/N0Q', window(0, 1));
    expect(fromFile.activeUri, 'live://KTLX/N0Q');

    expect(fromFile.sitesVisible, isTrue);
    fromFile.toggleSites();
    expect(fromFile.sitesVisible, isFalse);
  });

  group('recentring', () {
    const size = Size(400, 300);
    final oldView = viewMatrix(2, const Offset(-150, -40));

    for (final (name, newRange) in [('same range', 460.0), ('a TDWR', 90.0)]) {
      test('the new radar holds its screen position, then centres ($name)', () {
        final views = recenterViews(
          size: size,
          oldView: oldView,
          oldMaxRangeKm: 460,
          newMaxRangeKm: newRange,
          newSiteKm: (120, -60),
        );
        final old = RadarGeometry.fromView(size, 460, oldView);
        final jump = RadarGeometry.fromView(size, newRange, views.jump);
        final end = RadarGeometry.fromView(size, newRange, views.centred);
        final was = old.kmToScreen(120, -60);
        expect(jump.origin.dx, closeTo(was.dx, 1e-9));
        expect(jump.origin.dy, closeTo(was.dy, 1e-9));
        expect(jump.pxPerKm, closeTo(old.pxPerKm, 1e-9), reason: 'same zoom');
        expect(end.origin, size.center(Offset.zero));
        expect(end.pxPerKm, closeTo(old.pxPerKm, 1e-9));
      });
    }

    testWidgets('animateTo eases the view to its target', (tester) async {
      final view = TransformationController();
      addTearDown(view.dispose);
      await tester.pumpWidget(
        Directionality(
          textDirection: TextDirection.ltr,
          child: RadarViewport(
            filePath: 'unused',
            controller: view,
            sites: null,
          ),
        ),
      );
      final target = viewMatrix(1.5, const Offset(-40, 25));
      tester
          .state<RadarViewportState>(find.byType(RadarViewport))
          .animateTo(target, duration: const Duration(milliseconds: 300));
      await tester.pump(); // the animation's first frame
      await tester.pump(const Duration(milliseconds: 150));
      final mid = view.value.entry(0, 0);
      expect(mid, greaterThan(1.0));
      expect(mid, lessThan(1.5));
      await tester.pumpAndSettle();
      expect(view.value, target);
    });
  });
}
