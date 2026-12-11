import 'package:darxen/main.dart';
import 'package:darxen/src/app_prefs.dart';
import 'package:darxen/src/location_service.dart';
import 'package:darxen/src/startup_controller.dart';
import 'package:darxen/widgets/my_location_button.dart';
import 'package:darxen/widgets/site_switch_banner.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'fake_catalog.dart';
import 'fake_startup.dart';
import 'live_radar_controller_test.dart' show testAnnotationConfig;
import 'site_switch_test.dart' show FakeSources;

const tampa = Fix(lat: 28.05, lon: -82.45);
const jacksonville = Fix(lat: 30.33, lon: -81.66); // ~300 km from KTBW

void main() {
  late FakeSources fakes;
  late MemoryStore store;
  late FakeLocationService location;

  StartupController startup(WidgetTester tester) =>
      tester.state<RadarHomeState>(find.byType(RadarHome)).startup;

  /// The app on a remembered KTBW, picked by hand, with [saved] on top.
  Future<void> home(
    WidgetTester tester,
    FakeLocationService loc, {
    Map<String, String> saved = const {},
  }) async {
    fakes = FakeSources();
    location = loc;
    store = MemoryStore({
      'v1.site': 'KTBW',
      'v1.product': 'N0Q',
      'v1.siteChosenBy': 'manual',
      ...saved,
    });
    await tester.pumpWidget(
      MaterialApp(
        home: AppFrame(
          child: RadarHome(
            config: ValueNotifier(testAnnotationConfig),
            open: fakes.open,
            uriForSite: FakeSources.uriFor,
            catalog: FakeCatalog(),
            prefs: AppPrefs(store),
            location: loc,
            directory: FakeSiteDirectory(),
          ),
        ),
      ),
    );
    for (var i = 0; i < 4; i++) {
      await tester.pump();
    }
    await fakes.send(tester, 'live://KTBW/N0Q', const []);
  }

  Future<void> settle(WidgetTester tester) async {
    for (var i = 0; i < 6; i++) {
      await tester.pump();
    }
  }

  /// What the button over the map would show and do. (The map's overlay
  /// needs a decoded frame, which takes Rust; the button itself is tested
  /// on its own below.)
  MyLocationScope scope(WidgetTester tester) =>
      tester.widget<MyLocationScope>(find.byType(MyLocationScope));

  bool on(WidgetTester tester) => scope(tester).on;

  Future<void> tap(WidgetTester tester) async {
    scope(tester).onPressed();
    await settle(tester);
  }

  testWidgets('with a location, a tap recentres', (tester) async {
    await home(
      tester,
      FakeLocationService(statusValue: LocationStatus.granted, fix: tampa),
      saved: {'v1.locationOptIn': 'yes'},
    );
    await settle(tester);
    expect(on(tester), isTrue);
    final before = startup(tester).recenterRequests.value;

    await tap(tester);
    expect(startup(tester).recenterRequests.value, before + 1);
    expect(location.requests, 0, reason: 'no prompt');

    // G does the same.
    await tester.sendKeyEvent(LogicalKeyboardKey.keyG);
    await settle(tester);
    expect(startup(tester).recenterRequests.value, before + 2);
  });

  testWidgets(
    'said no at first: a tap asks again, then shows the dot and saves the '
    'opt-in, only suggesting the nearer radar',
    (tester) async {
      await home(
        tester,
        FakeLocationService(
          statusValue: LocationStatus.denied,
          requestResult: LocationStatus.granted,
          fix: jacksonville,
        ),
        saved: {'v1.locationOptIn': 'no'},
      );
      expect(on(tester), isFalse);
      expect(startup(tester).fix.value, isNull);
      final before = startup(tester).recenterRequests.value;

      await tap(tester);
      expect(location.requests, 1);
      expect(startup(tester).fix.value?.lat, jacksonville.lat, reason: 'dot');
      expect(store.values['v1.locationOptIn'], 'yes');
      expect(on(tester), isTrue);
      expect(startup(tester).recenterRequests.value, before + 1);
      expect(find.byType(SiteSwitchBanner), findsOneWidget);
      expect(startup(tester).suggestion?.icao, 'KJAX');
      expect(fakes.opened.map((o) => o.$1), [
        'live://KTBW/N0Q',
      ], reason: 'no switch on its own');
      expect(find.byKey(const Key('locationMessage')), findsNothing);
    },
  );

  testWidgets('saying no again stays quiet, and opted out', (tester) async {
    await home(
      tester,
      FakeLocationService(requestResult: LocationStatus.denied),
    );
    await tap(tester);
    expect(location.requests, 1);
    expect(store.values['v1.locationOptIn'], 'no');
    expect(find.byKey(const Key('locationMessage')), findsNothing);
    expect(on(tester), isFalse);
  });

  testWidgets('refused for good: a message whose action opens Settings', (
    tester,
  ) async {
    await home(
      tester,
      FakeLocationService(
        statusValue: LocationStatus.deniedForever,
        requestResult: LocationStatus.deniedForever,
      ),
    );
    await tap(tester);
    expect(
      find.text('Location is off for Darxen. Turn it on in Settings.'),
      findsOneWidget,
    );
    await tester.pump(const Duration(seconds: 1)); // slid in
    await tester.tap(find.text('Settings'));
    await settle(tester);
    expect(location.appSettingsOpened, 1);

    // Back from Settings with location allowed: on, with no prompt.
    location
      ..statusValue = LocationStatus.granted
      ..requestResult = LocationStatus.granted
      ..fix = tampa;
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.inactive);
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);
    await settle(tester);
    expect(startup(tester).fix.value?.lat, tampa.lat);
    expect(store.values['v1.locationOptIn'], 'yes');
    expect(on(tester), isTrue);
  });

  testWidgets('back from Settings still refused: stays off', (tester) async {
    await home(
      tester,
      FakeLocationService(
        statusValue: LocationStatus.deniedForever,
        requestResult: LocationStatus.deniedForever,
        fix: tampa,
      ),
    );
    await tap(tester);
    await tester.pump(const Duration(seconds: 1)); // slid in
    await tester.tap(find.text('Settings'));
    await settle(tester);
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.inactive);
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);
    await settle(tester);
    expect(location.requests, 1, reason: 'no second prompt');
    expect(startup(tester).fix.value, isNull);
    expect(on(tester), isFalse);
  });

  testWidgets('location services off: their settings', (tester) async {
    await home(
      tester,
      FakeLocationService(
        statusValue: LocationStatus.servicesOff,
        requestResult: LocationStatus.servicesOff,
      ),
    );
    await tap(tester);
    expect(find.text('Location is turned off on this device.'), findsOneWidget);
    await tester.pump(const Duration(seconds: 1)); // slid in
    await tester.tap(find.text('Settings'));
    await settle(tester);
    expect(location.locationSettingsOpened, 1);
  });

  testWidgets('no button where location is unsupported', (tester) async {
    await home(
      tester,
      FakeLocationService(statusValue: LocationStatus.unsupported),
    );
    expect(find.byType(MyLocationScope), findsNothing);
  });

  testWidgets('the button: its icon, a spinner while locating, and the tap', (
    tester,
  ) async {
    var taps = 0;
    Future<void> button({required bool on, bool locating = false}) =>
        tester.pumpWidget(
          MaterialApp(
            home: Center(
              child: MyLocationScope(
                on: on,
                locating: locating,
                onPressed: () => taps++,
                child: const MyLocationButton(),
              ),
            ),
          ),
        );
    Finder icon(IconData data) => find.byIcon(data);

    await button(on: false);
    expect(icon(Icons.location_disabled), findsOneWidget);
    expect(tester.getSize(find.byKey(const Key('myLocation'))).width, 48);
    await tester.tap(find.byKey(const Key('myLocation')));
    expect(taps, 1);
    expect(find.bySemanticsLabel('My location'), findsOneWidget);

    await button(on: true);
    expect(icon(Icons.my_location), findsOneWidget);

    await button(on: true, locating: true);
    expect(find.byType(CircularProgressIndicator), findsOneWidget);
    await tester.tap(find.byKey(const Key('myLocation')));
    expect(taps, 1, reason: 'already locating');
  });

  testWidgets('no button without a scope (the car)', (tester) async {
    await tester.pumpWidget(
      const MaterialApp(home: Center(child: MyLocationButton())),
    );
    expect(find.byKey(const Key('myLocation')), findsNothing);
  });

  test('each platform gets its own words', () {
    expect(locationMessage(LocateResult.blocked, web: false), (
      text: 'Location is off for Darxen. Turn it on in Settings.',
      settings: SettingsPage.app,
    ));
    expect(locationMessage(LocateResult.blocked, web: true), (
      text: 'Location is blocked for this site. Allow it from the address bar.',
      settings: null,
    ));
    expect(
      locationMessage(LocateResult.servicesOff, web: true)?.settings,
      isNull,
    );
    expect(locationMessage(LocateResult.noFix, web: false)?.text, isNotNull);
    expect(
      locationMessage(LocateResult.noFix, web: false, welcome: true),
      isNull,
      reason: 'the card says it',
    );
    for (final quiet in [
      LocateResult.denied,
      LocateResult.recentred,
      LocateResult.located,
      LocateResult.busy,
    ]) {
      expect(locationMessage(quiet, web: false), isNull);
    }
  });
}
