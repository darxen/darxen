import 'package:darxen/src/app_prefs.dart';
import 'package:darxen/src/hd_policy.dart';
import 'package:darxen/src/rust/api/live.dart';
import 'package:darxen/src/rust/api/products.dart';
import 'package:darxen/src/startup_controller.dart';
import 'package:darxen/widgets/product_toolbar.dart';
import 'package:darxen/widgets/radar_source_controller.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'fake_catalog.dart';
import 'fake_startup.dart';
import 'product_switch_test.dart' show frameInfo, uriForSite;
import 'radar_loop_player_test.dart' show window;
import 'site_switch_test.dart' show FakeSources;

void main() {
  test('HdPolicy: on for desktop and the web, opt-in on the phone', () {
    for (final p in [
      TargetPlatform.linux,
      TargetPlatform.windows,
      TargetPlatform.macOS,
    ]) {
      expect(HdPolicy.forPlatform(web: false, platform: p), HdPolicy.desktop);
    }
    expect(HdPolicy.forPlatform(web: true), HdPolicy.web);
    for (final p in [TargetPlatform.android, TargetPlatform.iOS]) {
      expect(HdPolicy.forPlatform(web: false, platform: p), HdPolicy.phone);
    }
    expect(HdPolicy.desktop.isOn(null), isTrue);
    expect(HdPolicy.web.isOn(null), isTrue);
    expect(HdPolicy.phone.isOn(null), isFalse);
    expect(HdPolicy.phone.isOn(true), isTrue);
    expect(HdPolicy.desktop.isOn(false), isFalse);
    expect(HdPolicy.none.isOn(true), isFalse);
    expect(HdPolicy.car.hasControl, isFalse);
    expect(HdPolicy.car.isOn(true), isTrue, reason: "the phone's choice");
    expect(HdPolicy.phone.hasControl && HdPolicy.desktop.hasControl, isTrue);
  });

  test('v1.hd round-trips, unset until chosen', () async {
    final store = MemoryStore();
    final prefs = AppPrefs(store);
    await prefs.load();
    expect(prefs.hd, isNull);
    await prefs.setHd(true);
    expect(store.values['v1.hd'], 'true');
    final again = AppPrefs(store);
    await again.load();
    expect(again.hd, isTrue);
    await again.setHd(false);
    await prefs.load();
    expect(prefs.hd, isFalse);
    store.values['v1.hd'] = 'maybe';
    await prefs.load();
    expect(prefs.hd, isNull, reason: 'malformed reads as unset');
    store.values['v1.hd'] = 'true';
    expect(await prefs.reloadHd(), isTrue);
    expect(prefs.hd, isTrue);
  });

  group('the effective product', () {
    late FakeSources fakes;
    late RadarSourceController sources;

    Future<void> start(
      WidgetTester tester, {
      String uri = 'live://KTBW/N0Q',
      bool hd = true,
    }) async {
      fakes = FakeSources();
      sources = RadarSourceController(
        uri,
        open: fakes.open,
        uriForSite: uriForSite,
        catalog: FakeCatalog(),
        hd: hd,
      );
      addTearDown(sources.dispose);
      await fakes.send(tester, sources.activeUri!, window(0, 3));
    }

    Future<void> show(WidgetTester tester, String uri) =>
        fakes.send(tester, uri, window(0, 3));

    testWidgets('HD where the tilt has it, standard where not', (tester) async {
      await start(tester);
      expect(sources.activeUri, 'live://KTBW/N0B', reason: 'N0Q opens in HD');
      expect(sources.selectedIsHd && sources.selectedHasHd, isTrue);
      expect(sources.hdUnavailableReason, isNull);

      sources.selectProduct(Family.velocity);
      await show(tester, 'live://KTBW/N0G');
      expect(sources.activeUri, 'live://KTBW/N0G');

      // Velocity 2.4° has none: the standard product, the switch kept.
      sources.selectTilt('2');
      await show(tester, 'live://KTBW/N2U');
      expect(sources.activeUri, 'live://KTBW/N2U');
      expect(sources.hd, isTrue);
      expect(
        sources.hdUnavailableReason,
        "HD isn't available for Velocity ~2.4°",
      );
      sources.noteFrame(frameInfo(elevation: 2.4));
      expect(
        sources.hdUnavailableReason,
        "HD isn't available for Velocity 2.4°",
      );

      // Back to a tilt with HD: HD again.
      sources.selectTilt('1');
      await show(tester, 'live://KTBW/N1G');
      expect(sources.activeUri, 'live://KTBW/N1G');

      // A family without HD.
      sources.selectProduct(Family.correlationCoefficient);
      await show(tester, 'live://KTBW/N1C');
      expect(sources.activeUri, 'live://KTBW/N1C');
      expect(sources.selectedIsHd, isFalse);
    });

    testWidgets('a TDWR has none, and back at a WSR-88D HD returns', (
      tester,
    ) async {
      await start(tester);
      sources.selectSite('TTPA');
      await show(tester, 'live://TTPA/TZL');
      expect(sources.activeUri, 'live://TTPA/TZL');
      expect(sources.hdUnavailableReason, "HD isn't available for TDWR sites");
      sources.selectSite('KJAX');
      await show(tester, 'live://KJAX/N0B');
      expect(sources.activeUri, 'live://KJAX/N0B');
    });

    testWidgets('the switch flips at once, the other resolution warm', (
      tester,
    ) async {
      await start(tester);
      final hd = sources.active;
      sources.toggleHd();
      expect(sources.hd, isFalse);
      await show(tester, 'live://KTBW/N0Q');
      expect(sources.activeUri, 'live://KTBW/N0Q');
      expect(sources.warm, same(hd));
      sources.toggleHd();
      expect(sources.activeUri, 'live://KTBW/N0B', reason: 'instant');
      expect(sources.active, same(hd));
      expect(fakes.opened.where((o) => o.$1 == 'live://KTBW/N0B').length, 1);
      expect(sources.hasPrevious, isFalse, reason: 'no product of its own');
    });

    testWidgets('with HD off, a remembered HD product opens standard', (
      tester,
    ) async {
      await start(tester, uri: 'live://KTBW/N0B', hd: false);
      expect(sources.activeUri, 'live://KTBW/N0Q');
      sources.selectProduct(Family.velocity);
      await show(tester, 'live://KTBW/N0U');
      expect(sources.activeUri, 'live://KTBW/N0U');
    });
  });

  group('falling back', () {
    late FakeSources fakes;
    late RadarSourceController sources;

    Future<void> start(WidgetTester tester) async {
      fakes = FakeSources();
      sources = RadarSourceController(
        'live://KTBW/N0Q',
        open: fakes.open,
        uriForSite: uriForSite,
        catalog: FakeCatalog(),
        hd: true,
      );
      addTearDown(sources.dispose);
    }

    Future<void> unreachable(WidgetTester tester, String uri) => fakes.send(
      tester,
      uri,
      const [],
      error: 'GET: connection refused',
      errorKind: LiveErrorKind.unreachable,
    );

    testWidgets('two failed HD polls show the standard product, noted', (
      tester,
    ) async {
      await start(tester);
      expect(sources.activeUri, 'live://KTBW/N0B');
      await unreachable(tester, 'live://KTBW/N0B');
      expect(sources.activeUri, 'live://KTBW/N0B', reason: 'one is not two');
      await unreachable(tester, 'live://KTBW/N0B');
      await tester.pump();
      expect(fakes.opened.last.$1, 'live://KTBW/N0Q');
      await fakes.send(tester, 'live://KTBW/N0Q', window(0, 3));
      expect(sources.activeUri, 'live://KTBW/N0Q');
      expect(sources.hd, isTrue, reason: 'the switch stays on');
      expect(sources.hdFellBack, isTrue);
      expect(sources.status, (
        text: 'HD unavailable, showing standard',
        error: false,
      ));

      // Fifteen minutes on, HD is tried again.
      await tester.pump(const Duration(minutes: 15));
      expect(fakes.opened.last.$1, 'live://KTBW/N0B');
      expect(sources.hdFellBack, isFalse);
      expect(
        sources.status,
        isNot((text: 'HD unavailable, showing standard', error: false)),
      );
    });

    testWidgets('an empty bucket falls back after the first listing', (
      tester,
    ) async {
      await start(tester);
      await fakes.send(tester, 'live://KTBW/N0B', const [], noFrames: true);
      await tester.pump();
      expect(fakes.opened.last.$1, 'live://KTBW/N0Q');
      await fakes.send(tester, 'live://KTBW/N0Q', window(0, 3));
      expect(sources.activeUri, 'live://KTBW/N0Q');

      // The next product switch tries HD again.
      sources.selectProduct(Family.velocity);
      expect(fakes.opened.last.$1, 'live://KTBW/N0G');
      expect(sources.hdFellBack, isFalse);
    });

    testWidgets('a poll that works resets the count', (tester) async {
      await start(tester);
      await fakes.send(tester, 'live://KTBW/N0B', window(0, 3));
      await unreachable(tester, 'live://KTBW/N0B');
      await fakes.send(tester, 'live://KTBW/N0B', window(0, 3));
      await unreachable(tester, 'live://KTBW/N0B');
      await tester.pump();
      expect(sources.activeUri, 'live://KTBW/N0B');
      expect(sources.hdFellBack, isFalse);
    });
  });

  group('the toolbar', () {
    late FakeSources fakes;
    late RadarSourceController sources;

    Future<void> pumpBar(
      WidgetTester tester, {
      double width = 900,
      bool hdControl = true,
    }) async {
      fakes = FakeSources();
      sources = RadarSourceController(
        'live://KTBW/N0Q',
        open: fakes.open,
        uriForSite: uriForSite,
        catalog: FakeCatalog(),
      );
      addTearDown(sources.dispose);
      await tester.pumpWidget(
        MaterialApp(
          home: Align(
            alignment: Alignment.topLeft,
            child: SizedBox(
              width: width,
              height: 600,
              child: ProductShortcuts(
                controller: sources,
                hdControl: hdControl,
                child: Column(
                  children: [
                    ProductToolbar(controller: sources, hdControl: hdControl),
                    const Expanded(
                      child: Focus(autofocus: true, child: SizedBox.expand()),
                    ),
                  ],
                ),
              ),
            ),
          ),
        ),
      );
      await fakes.send(tester, 'live://KTBW/N0Q', window(0, 3));
      await tester.pump();
    }

    ProductChip hdChip(WidgetTester tester) =>
        tester.widget<ProductChip>(find.byKey(const Key('hdChip')));

    testWidgets('the HD chip toggles, and says why it is disabled', (
      tester,
    ) async {
      await pumpBar(tester);
      expect(hdChip(tester).selected, isFalse);
      expect(hdChip(tester).enabled, isTrue);
      expect(hdChip(tester).tooltip, hdTooltip);
      await tester.tap(find.byKey(const Key('hdChip')));
      await tester.pump();
      expect(sources.hd, isTrue);
      expect(fakes.opened.last.$1, 'live://KTBW/N0B');
      await fakes.send(tester, 'live://KTBW/N0B', window(0, 3));
      expect(hdChip(tester).selected, isTrue);

      // Velocity 2.4°: disabled, saying why.
      sources.selectProduct(Family.velocity, tiltId: '2');
      await fakes.send(tester, 'live://KTBW/N2U', window(0, 3));
      expect(hdChip(tester).enabled, isFalse);
      expect(hdChip(tester).selected, isFalse);
      expect(hdChip(tester).tooltip, "HD isn't available for Velocity ~2.4°");

      // `H` does nothing there, and toggles where HD exists.
      await tester.sendKeyEvent(LogicalKeyboardKey.keyH);
      expect(sources.hd, isTrue);
      sources.selectTilt('0');
      await fakes.send(tester, 'live://KTBW/N0G', window(0, 3));
      await tester.sendKeyEvent(LogicalKeyboardKey.keyH);
      expect(sources.hd, isFalse);
      expect(fakes.opened.last.$1, 'live://KTBW/N0U');
    });

    testWidgets('the compact layout has HD in the product menu', (
      tester,
    ) async {
      // Tall enough for the whole menu.
      tester.view.physicalSize = const Size(400, 1400);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await pumpBar(tester, width: 400);
      expect(find.byKey(const Key('hdChip')), findsNothing);
      await tester.tap(find.byKey(const Key('productMenu')));
      await tester.pumpAndSettle();
      expect(
        find.text('Super-resolution: ¼ km detail, about 6× the data'),
        findsOneWidget,
      );
      await tester.tap(find.byKey(const Key('hdMenuItem')));
      await tester.pumpAndSettle();
      expect(sources.hd, isTrue);
      expect(fakes.opened.last.$1, 'live://KTBW/N0B');
    });

    testWidgets('without the control: no chip, no menu item, no key', (
      tester,
    ) async {
      await pumpBar(tester, hdControl: false);
      expect(find.byKey(const Key('hdChip')), findsNothing);
      await tester.sendKeyEvent(LogicalKeyboardKey.keyH);
      expect(sources.hd, isFalse);
      await tester.pumpWidget(const SizedBox());
      await pumpBar(tester, width: 400, hdControl: false);
      await tester.tap(find.byKey(const Key('productMenu')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('hdMenuItem')), findsNothing);
    });
  });

  group('startup', () {
    Future<(StartupController, FakeSources, MemoryStore)> boot(
      WidgetTester tester,
      HdPolicy policy, {
      Map<String, String> saved = const {},
    }) async {
      final fakes = FakeSources();
      final store = MemoryStore({'v1.site': 'KTBW', ...saved});
      final startup = StartupController(
        prefs: AppPrefs(store),
        location: FakeLocationService(),
        directory: FakeSiteDirectory(),
        open: fakes.open,
        uriForSite: FakeSources.uriFor,
        catalog: FakeCatalog(),
        hdPolicy: policy,
      );
      addTearDown(startup.dispose);
      await startup.start();
      await tester.pump();
      return (startup, fakes, store);
    }

    testWidgets('the default holds until the user turns the switch', (
      tester,
    ) async {
      final (startup, fakes, store) = await boot(tester, HdPolicy.phone);
      expect(fakes.opened.single.$1, 'live://KTBW/N0Q', reason: 'phone: off');
      expect(store.values.containsKey('v1.hd'), isFalse);
      startup.sources!.toggleHd();
      await tester.pump();
      expect(store.values['v1.hd'], 'true');

      final (_, desktop, _) = await boot(tester, HdPolicy.desktop);
      expect(desktop.opened.single.$1, 'live://KTBW/N0B', reason: 'on');
      final (_, saved, _) = await boot(
        tester,
        HdPolicy.desktop,
        saved: {'v1.hd': 'false'},
      );
      expect(saved.opened.single.$1, 'live://KTBW/N0Q', reason: 'turned off');
    });

    testWidgets("the car follows the phone's switch, and saves nothing", (
      tester,
    ) async {
      final (car, fakes, store) = await boot(tester, HdPolicy.car);
      expect(fakes.opened.single.$1, 'live://KTBW/N0Q');
      await fakes.send(tester, 'live://KTBW/N0Q', window(0, 3));
      // The phone app turns HD on.
      store.values['v1.hd'] = 'true';
      await car.followSavedHd();
      await tester.pump();
      expect(car.sources!.hd, isTrue);
      expect(fakes.opened.last.$1, 'live://KTBW/N0B');
      store.values['v1.hd'] = 'false';
      await car.followSavedHd();
      await tester.pump();
      expect(car.sources!.hd, isFalse);
      expect(store.values['v1.hd'], 'false', reason: 'the car never writes');
    });
  });
}
