import 'package:darxen/main.dart';
import 'package:darxen/src/app_navigation.dart';
import 'package:darxen/src/app_prefs.dart';
import 'package:darxen/src/location_service.dart';
import 'package:darxen/src/rust/api/annotation.dart';
import 'package:darxen/src/rust/api/live.dart';
import 'package:darxen/src/rust/api/sites.dart';
import 'package:darxen/src/rust/frb_generated.dart';
import 'package:darxen/src/site_status.dart';
import 'package:darxen/widgets/national_map_view.dart';
import 'package:darxen/widgets/radar_geometry.dart';
import 'package:darxen/widgets/radar_info_overlay.dart';
import 'package:darxen/widgets/radar_view.dart';
import 'package:darxen/widgets/radar_viewport.dart';
import 'package:darxen/widgets/site_layer.dart';
import 'package:flutter/gestures.dart' show kDoubleTapTimeout;
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:material_ui/material_ui.dart';

import '../test/app_navigation_test.dart' show FakeBrowser;
import '../test/fake_startup.dart';
import '../test/site_status_test.dart' show FakeStatusApi;
import '../test/site_switch_test.dart' show FakeSources;

Future<void> _waitUntil(WidgetTester tester, bool Function() condition) async {
  for (var i = 0; i < 400 && !condition(); i++) {
    await tester.runAsync(
      () => Future<void>.delayed(const Duration(milliseconds: 25)),
    );
    await tester.pump();
  }
  expect(condition(), isTrue, reason: 'condition never became true');
}

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  setUpAll(() async => RustLib.init());

  testWidgets(
    'first launch: the national map; a pip opens that radar from where it sat, and is remembered',
    (tester) async {
      final fakes = FakeSources();
      final store = MemoryStore();
      final config = ValueNotifier(
        defaultAnnotationConfig().copyWith(time: TimeDisplay.utc),
      );
      await tester.pumpWidget(
        MaterialApp(
          home: Align(
            alignment: Alignment.topLeft,
            child: SizedBox(
              width: 800,
              height: 600,
              child: RadarHome(
                config: config,
                open: fakes.open,
                prefs: AppPrefs(store),
                location: FakeLocationService(
                  statusValue: LocationStatus.unsupported,
                ),
              ),
            ),
          ),
        ),
      );
      List<CustomPainter?> painters() => tester
          .widgetList<CustomPaint>(find.byType(CustomPaint))
          .map((p) => p.painter)
          .toList();
      final national = find.byKey(const Key('nationalMap'));
      await _waitUntil(
        tester,
        () =>
            national.evaluate().isNotEmpty &&
            painters().any((p) => p is SitePainter),
      );
      expect(find.byKey(const Key('welcomeCard')), findsOneWidget);
      expect(
        find.byKey(const Key('useMyLocation')),
        findsNothing,
        reason: 'no location support',
      );
      expect(painters().whereType<RadarPainter>(), isEmpty, reason: 'no radar');

      // The national view: 4,800 km across the width.
      final view = tester.widget<RadarViewport>(national).controller!;
      final mapRect = tester.getRect(national);
      final geometry = RadarGeometry.fromView(mapRect.size, 460, view.value);
      expect(mapRect.width / geometry.pxPerKm, closeTo(nationalMapKmAcross, 1));

      // KTBW's pip, where the national projection puts it.
      final tbw = radarSites().firstWhere((s) => s.icao == 'KTBW');
      final (x, y) = projectPoint(
        siteLat: nationalMapCenter.$1,
        siteLon: nationalMapCenter.$2,
        lat: tbw.latDeg,
        lon: tbw.lonDeg,
      );
      final pip = mapRect.topLeft + geometry.kmToScreen(x, y);
      await tester.tapAt(pip);
      await tester.pump(kDoubleTapTimeout + const Duration(milliseconds: 20));
      expect(fakes.opened.last.$1, 'live://KTBW/N0Q');
      expect(
        find.byKey(const Key('welcomeCard')),
        findsNothing,
        reason: 'switching',
      );

      // Every mock:// frame is KTBW.
      await fakes.send(tester, 'live://KTBW/N0Q', [
        for (var i = 0; i < 2; i++)
          LiveFrameInfo(
            path: 'mock://t$i',
            scanTimeEpoch: 1794931200 + 300 * i,
            seq: i,
            cut: FrameCut.unknown,
            sailsIndex: 0,
          ),
      ]);
      RadarPainter? radar() => painters().whereType<RadarPainter>().firstOrNull;
      await _waitUntil(tester, () => radar() != null);
      final live = radar()!.view! as TransformationController;
      final liveRect = tester.getRect(find.byType(RadarView));
      final range = radar()!.viewRangeKm;
      RadarGeometry liveGeometry() =>
          RadarGeometry.fromView(liveRect.size, range, live.value);
      final origins = <Offset>[liveRect.topLeft + liveGeometry().origin];
      void record() => origins.add(liveRect.topLeft + liveGeometry().origin);
      live.addListener(record);
      addTearDown(() => live.removeListener(record));

      // It glides to the centre, at the national map's scale.
      final centre = liveRect.center;
      await _waitUntil(tester, () => (origins.last - centre).distance < 1);
      expect(
        liveGeometry().pxPerKm,
        closeTo(geometry.pxPerKm, 1e-6),
        reason: 'the zoom carries over',
      );
      expect(
        (origins.first - pip).distance,
        lessThan((origins.first - centre).distance),
        reason: 'it starts nearer where the pip was than the centre',
      );
      // Started at the pip and ended centred: at least two views (a slow
      // run may draw the 300 ms glide in a single further frame).
      expect(
        origins.length,
        greaterThanOrEqualTo(2),
        reason: 'moved from the pip to the centre',
      );

      expect(store.values['v1.site'], 'KTBW');
      expect(store.values['v1.siteChosenBy'], 'manual');
      expect(store.values['v1.recentSites'], 'KTBW');
      await tester.pumpWidget(const SizedBox());
    },
  );

  testWidgets(
    'a radar picked from the chooser glides in and zooms until its range fills the view',
    (tester) async {
      final fakes = FakeSources();
      final config = ValueNotifier(
        defaultAnnotationConfig().copyWith(time: TimeDisplay.utc),
      );
      await tester.pumpWidget(
        MaterialApp(
          home: Align(
            alignment: Alignment.topLeft,
            child: SizedBox(
              width: 800,
              height: 600,
              child: RadarHome(
                config: config,
                open: fakes.open,
                prefs: AppPrefs(MemoryStore()),
                location: FakeLocationService(
                  statusValue: LocationStatus.unsupported,
                ),
              ),
            ),
          ),
        ),
      );
      final national = find.byKey(const Key('nationalMap'));
      await _waitUntil(tester, () => national.evaluate().isNotEmpty);
      final nationalView = tester.widget<RadarViewport>(national).controller!;
      final nationalPxPerKm = RadarGeometry.fromView(
        tester.getSize(national),
        460,
        nationalView.value,
      ).pxPerKm;

      await tester.tap(find.byKey(const Key('chooseRadar')));
      await tester.pumpAndSettle();
      await tester.enterText(find.byKey(const Key('chooserSearch')), 'KTBW');
      await tester.pump(const Duration(milliseconds: 150));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('chooserRow-0')));
      await tester.pumpAndSettle();
      expect(fakes.opened.last.$1, 'live://KTBW/N0Q');

      await fakes.send(tester, 'live://KTBW/N0Q', [
        for (var i = 0; i < 2; i++)
          LiveFrameInfo(
            path: 'mock://t$i',
            scanTimeEpoch: 1794931200 + 300 * i,
            seq: i,
            cut: FrameCut.unknown,
            sailsIndex: 0,
          ),
      ]);
      List<CustomPainter?> painters() => tester
          .widgetList<CustomPaint>(find.byType(CustomPaint))
          .map((p) => p.painter)
          .toList();
      RadarPainter? radar() => painters().whereType<RadarPainter>().firstOrNull;
      await _waitUntil(tester, () => radar() != null);
      final live = radar()!.view! as TransformationController;
      final liveRect = tester.getRect(find.byType(RadarView));
      final range = radar()!.viewRangeKm;
      final frameRange = radar()!.sweep.frame.maxRangeKm;
      RadarGeometry liveGeometry() =>
          RadarGeometry.fromView(liveRect.size, range, live.value);
      final fitted = liveRect.size.shortestSide / 2 / frameRange;
      await _waitUntil(
        tester,
        () =>
            (liveRect.topLeft + liveGeometry().origin - liveRect.center)
                    .distance <
                1 &&
            (liveGeometry().pxPerKm - fitted).abs() < 1e-6,
      );
      expect(
        fitted,
        greaterThan(nationalPxPerKm * 2),
        reason: 'zoomed in from the national map',
      );
      await tester.pumpWidget(const SizedBox());
    },
  );

  testWidgets('the outage notices are asked for once the radar has a scan', (
    tester,
  ) async {
    final fakes = FakeSources();
    final api = FakeStatusApi();
    final feed = SiteStatusFeed(api: api);
    await tester.pumpWidget(
      MaterialApp(
        home: RadarHome(
          config: ValueNotifier(defaultAnnotationConfig()),
          open: fakes.open,
          prefs: AppPrefs(
            MemoryStore({'v1.site': 'KTBW', 'v1.siteChosenBy': 'manual'}),
          ),
          location: FakeLocationService(statusValue: LocationStatus.denied),
          siteStatus: feed,
        ),
      ),
    );
    await _waitUntil(tester, () => fakes.opened.isNotEmpty);
    final uri = fakes.opened.single.$1;
    await fakes.send(tester, uri, const [], listed: false);
    expect(api.indexCalls, 0);
    expect(api.asked, isEmpty);

    await fakes.send(tester, uri, [
      LiveFrameInfo(
        path: 'mock://t0',
        scanTimeEpoch: DateTime.now().millisecondsSinceEpoch ~/ 1000 - 60,
        seq: 0,
        cut: FrameCut.unknown,
        sailsIndex: 0,
      ),
    ]);
    expect(api.indexCalls, 1);
    expect(api.asked, ['KTBW']);
    await tester.pumpWidget(const SizedBox());
    feed.dispose();
  });

  testWidgets(
    'Back to the national map and Forward again; an unknown radar is explained',
    (tester) async {
      final fakes = FakeSources();
      final browser = FakeBrowser('/KXYZ/N0Q');
      final navigation = AppNavigation(provider: browser, go: browser.go);
      navigation.radar = AppFrame(
        child: RadarHome(
          config: ValueNotifier(defaultAnnotationConfig()),
          open: fakes.open,
          prefs: AppPrefs(MemoryStore({'v1.site': 'KJAX'})),
          location: FakeLocationService(statusValue: LocationStatus.denied),
          navigation: navigation,
        ),
      );
      await tester.pumpWidget(
        MaterialApp.router(
          routeInformationProvider: browser,
          routeInformationParser: const HistoryEntryParser(),
          routerDelegate: navigation,
        ),
      );
      final national = find.byKey(const Key('nationalMap'));
      final welcome = find.byKey(const Key('welcomeCard'));
      final radar = find.byWidgetPredicate(
        (w) => w is CustomPaint && w.painter is RadarPainter,
      );
      await _waitUntil(tester, () => welcome.evaluate().isNotEmpty);
      expect(find.text("There's no radar called KXYZ"), findsOneWidget);
      expect(browser.addresses, ['/']);

      final home = tester.state<RadarHomeState>(find.byType(RadarHome));
      final frames = [
        for (var i = 0; i < 2; i++)
          LiveFrameInfo(
            path: 'mock://t$i',
            scanTimeEpoch: 1794931200 + 300 * i,
            seq: i,
            cut: FrameCut.unknown,
            sailsIndex: 0,
          ),
      ];
      for (var visit = 0; visit < 2; visit++) {
        visit == 0 ? home.startup.chooseSite('KTBW') : browser.go(1);
        await tester.pump();
        expect(browser.addresses, ['/', '/KTBW/N0Q']);
        await fakes.send(tester, 'live://KTBW/N0Q', frames);
        await _waitUntil(tester, () => radar.evaluate().isNotEmpty);
        expect(national, findsNothing);
        browser.go(-1);
        await _waitUntil(tester, () => welcome.evaluate().isNotEmpty);
        expect(national, findsOneWidget);
        expect(radar, findsNothing);
      }
      await tester.pumpWidget(const SizedBox());
      navigation.dispose();
    },
  );
}
