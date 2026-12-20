import 'package:darxen/src/app_prefs.dart';
import 'package:darxen/src/hd_policy.dart';
import 'package:darxen/src/rust/api/products.dart';
import 'package:darxen/src/startup_controller.dart';
import 'package:darxen/widgets/product_toolbar.dart';
import 'package:darxen/widgets/radar_source_controller.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'fake_catalog.dart';
import 'fake_startup.dart';
import 'product_switch_test.dart' show uriForSite;
import 'radar_loop_player_test.dart' show window;
import 'site_switch_test.dart' show FakeSources;

void main() {
  test('v1.smooth round-trips, off until turned on', () async {
    final store = MemoryStore();
    final prefs = AppPrefs(store);
    await prefs.load();
    expect(prefs.smooth, isFalse);
    await prefs.setSmooth(true);
    expect(store.values['v1.smooth'], 'true');
    final again = AppPrefs(store);
    await again.load();
    expect(again.smooth, isTrue);
    store.values['v1.smooth'] = 'false';
    expect(await again.reloadSmooth(), isFalse);
    store.values['v1.smooth'] = 'maybe';
    await again.load();
    expect(again.smooth, isFalse, reason: 'malformed reads as off');
  });

  group('the toolbar', () {
    late FakeSources fakes;
    late RadarSourceController sources;

    Future<void> pumpBar(WidgetTester tester, {double width = 900}) async {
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
                child: Column(
                  children: [
                    ProductToolbar(controller: sources),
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

    ProductChip chip(WidgetTester tester) =>
        tester.widget<ProductChip>(find.byKey(const Key('smoothChip')));

    testWidgets('the chip and M toggle it, without opening a product', (
      tester,
    ) async {
      await pumpBar(tester);
      final opened = fakes.opened.length;
      expect(chip(tester).selected, isFalse);
      expect(chip(tester).enabled, isTrue);
      expect(chip(tester).tooltip, smoothTooltip);
      await tester.tap(find.byKey(const Key('smoothChip')));
      await tester.pump();
      expect(sources.smooth, isTrue);
      expect(chip(tester).selected, isTrue);
      await tester.sendKeyEvent(LogicalKeyboardKey.keyM);
      await tester.pump();
      expect(sources.smooth, isFalse);
      expect(fakes.opened.length, opened, reason: 'only how it draws');
    });

    testWidgets('disabled on HCA, saying why, and M does nothing there', (
      tester,
    ) async {
      await pumpBar(tester);
      sources.setSmooth(true);
      sources.selectProduct(Family.hydrometeorClass);
      await fakes.send(tester, 'live://KTBW/N0H', window(0, 3));
      await tester.pump();
      expect(chip(tester).enabled, isFalse);
      expect(chip(tester).selected, isFalse);
      expect(chip(tester).tooltip, "Classes can't be blended");
      await tester.sendKeyEvent(LogicalKeyboardKey.keyM);
      expect(sources.smooth, isTrue, reason: 'kept for the next product');
      sources.selectProduct(Family.reflectivity);
      await fakes.send(tester, 'live://KTBW/N0Q', window(0, 3));
      await tester.pump();
      expect(chip(tester).selected, isTrue);
    });

    testWidgets('the compact layout has Smooth in the product menu', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(400, 1400);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await pumpBar(tester, width: 400);
      expect(find.byKey(const Key('smoothChip')), findsNothing);
      await tester.tap(find.byKey(const Key('productMenu')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('smoothMenuItem')));
      await tester.pumpAndSettle();
      expect(sources.smooth, isTrue);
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

    testWidgets('off by default everywhere; turned on, it is saved', (
      tester,
    ) async {
      for (final policy in [HdPolicy.phone, HdPolicy.desktop, HdPolicy.web]) {
        final (startup, _, store) = await boot(tester, policy);
        expect(startup.sources!.smooth, isFalse);
        expect(store.values.containsKey('v1.smooth'), isFalse);
      }
      final (startup, _, store) = await boot(tester, HdPolicy.phone);
      startup.sources!.toggleSmooth();
      await tester.pump();
      expect(store.values['v1.smooth'], 'true');
      final (again, _, _) = await boot(
        tester,
        HdPolicy.phone,
        saved: {'v1.smooth': 'true'},
      );
      expect(again.sources!.smooth, isTrue);
    });

    testWidgets("the car follows the phone's switch, and saves nothing", (
      tester,
    ) async {
      final (car, fakes, store) = await boot(tester, HdPolicy.car);
      await fakes.send(tester, 'live://KTBW/N0Q', window(0, 3));
      expect(car.sources!.smooth, isFalse);
      store.values['v1.smooth'] = 'true';
      await car.followSavedSmooth();
      await tester.pump();
      expect(car.sources!.smooth, isTrue);
      store.values['v1.smooth'] = 'false';
      await car.followSavedSmooth();
      await tester.pump();
      expect(car.sources!.smooth, isFalse);
      expect(
        store.values['v1.smooth'],
        'false',
        reason: 'the car never writes',
      );
    });
  });
}
