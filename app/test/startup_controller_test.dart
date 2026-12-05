import 'package:darxen/src/app_prefs.dart';
import 'package:darxen/src/location_service.dart';
import 'package:darxen/src/startup_controller.dart';
import 'package:flutter_test/flutter_test.dart';

import 'fake_catalog.dart';
import 'fake_startup.dart';
import 'radar_loop_player_test.dart' show window;
import 'site_switch_test.dart' show FakeSources;

const tampa = Fix(lat: 28.05, lon: -82.45);
const jacksonville = Fix(lat: 30.33, lon: -81.66); // ~300 km from KTBW

void main() {
  late FakeSources fakes;
  late MemoryStore store;
  late FakeLocationService location;
  late StartupController startup;

  Future<void> settle(WidgetTester tester) async {
    for (var i = 0; i < 4; i++) {
      await tester.pump();
    }
  }

  Future<void> boot(
    WidgetTester tester, {
    Map<String, String>? saved,
    FakeLocationService? loc,
    String sourceOverride = '',
    Duration refreshEvery = const Duration(minutes: 15),
    bool askEachLoad = false,
  }) async {
    fakes = FakeSources();
    store = MemoryStore({...?saved});
    location = loc ?? FakeLocationService();
    startup = StartupController(
      prefs: AppPrefs(store),
      location: location,
      directory: FakeSiteDirectory(),
      sourceOverride: sourceOverride,
      open: fakes.open,
      uriForSite: FakeSources.uriFor,
      catalog: FakeCatalog(),
      refreshEvery: refreshEvery,
      askEachLoad: askEachLoad,
    );
    addTearDown(startup.dispose);
    await startup.start();
    await settle(tester);
  }

  /// A remembered KTBW, chosen [by], opted in and granted, the device at [at].
  Future<void> relaunch(
    WidgetTester tester,
    SiteChosenBy by,
    Fix at, {
    Duration? refreshEvery,
  }) => boot(
    tester,
    saved: {
      'v1.site': 'KTBW',
      'v1.product': 'N0Q',
      'v1.siteChosenBy': by.name,
      'v1.locationOptIn': 'yes',
    },
    loc: FakeLocationService(statusValue: LocationStatus.granted, fix: at),
    refreshEvery: refreshEvery ?? const Duration(minutes: 15),
  );

  testWidgets('the RADAR_FILE override bypasses everything', (tester) async {
    await boot(
      tester,
      saved: {'v1.site': 'KTBW'},
      loc: FakeLocationService(statusValue: LocationStatus.granted, fix: tampa),
      sourceOverride: 'live://KTLX/N0Q',
    );
    expect(startup.phase, StartupPhase.radar);
    expect(startup.sources!.activeUri, 'live://KTLX/N0Q');
    expect(fakes.opened.map((o) => o.$1), ['live://KTLX/N0Q']);
    expect((location.requests, location.currents), (0, 0));
    await fakes.send(tester, 'live://KTLX/N0Q', window(0, 3));
    expect(store.values, {'v1.site': 'KTBW'}, reason: 'nothing remembered');
  });

  testWidgets(
    'first launch: the national map, then "Use my location" opens the nearest radar',
    (tester) async {
      await boot(
        tester,
        loc: FakeLocationService(
          requestResult: LocationStatus.granted,
          fix: tampa,
        ),
      );
      expect(startup.phase, StartupPhase.national);
      expect(startup.showWelcome, isTrue);
      expect(startup.locationAvailable, isTrue);
      expect(fakes.opened, isEmpty);

      await startup.useMyLocation();
      await settle(tester);
      expect(location.requests, 1);
      expect(fakes.opened.last.$1, 'live://KTBW/N0Q');
      expect(startup.showWelcome, isFalse, reason: 'switching');
      await fakes.send(tester, 'live://KTBW/N0Q', window(0, 3));
      expect(startup.sources!.activeSite, 'KTBW');
      final prefs = AppPrefs(store);
      await prefs.load();
      expect(
        (prefs.site, prefs.siteChosenBy, prefs.locationOptIn),
        ('KTBW', SiteChosenBy.location, LocationOptIn.yes),
      );
      expect(prefs.siteChosenAt, (lat: 28.05, lon: -82.45));
      expect(startup.fix.value?.lat, 28.05, reason: 'the dot');
    },
  );

  testWidgets('a denial keeps the card, with its message', (tester) async {
    await boot(
      tester,
      loc: FakeLocationService(requestResult: LocationStatus.denied),
    );
    await startup.useMyLocation();
    await settle(tester);
    expect(startup.showWelcome, isTrue);
    expect(startup.welcomeMessage, "Couldn't get your location");
    expect(fakes.opened, isEmpty);
    expect(store.values['v1.locationOptIn'], 'no');

    // No fix in time: the same message, still opted in.
    await boot(
      tester,
      loc: FakeLocationService(requestResult: LocationStatus.granted),
    );
    await startup.useMyLocation();
    expect(startup.welcomeMessage, "Couldn't get your location");
    expect(store.values['v1.locationOptIn'], 'yes');
  });

  testWidgets('without location support there is no "Use my location"', (
    tester,
  ) async {
    await boot(
      tester,
      loc: FakeLocationService(statusValue: LocationStatus.unsupported),
    );
    expect(startup.locationAvailable, isFalse);
  });

  testWidgets(
    'a relaunch opens the remembered radar at once, never prompting',
    (tester) async {
      await boot(
        tester,
        saved: {
          'v1.site': 'KTBW',
          'v1.product': 'N0U',
          'v1.locationOptIn': 'yes',
        },
        loc: FakeLocationService(
          statusValue: LocationStatus.denied,
          fix: tampa,
        ),
      );
      expect(startup.phase, StartupPhase.radar);
      expect(fakes.opened.map((o) => o.$1), ['live://KTBW/N0U']);
      expect(
        (location.requests, location.currents),
        (0, 0),
        reason: 'not granted: no fix, no prompt',
      );

      // Granted: a background fix, still no prompt; Tampa: no switch.
      await relaunch(tester, SiteChosenBy.location, tampa);
      expect((location.requests, location.currents), (0, 1));
      expect(fakes.opened.map((o) => o.$1), ['live://KTBW/N0Q']);
      expect(startup.fix.value?.lat, 28.05);
    },
  );

  testWidgets(
    'web: an opted-in user granted for one load only is asked once per load',
    (tester) async {
      const optedIn = {
        'v1.site': 'KTBW',
        'v1.product': 'N0Q',
        'v1.locationOptIn': 'yes',
      };
      // The permission query answers "prompt"; the browser's prompt (or its
      // per-session grant) gives a fix.
      await boot(
        tester,
        saved: optedIn,
        loc: FakeLocationService(
          statusValue: LocationStatus.denied,
          fix: tampa,
        ),
        refreshEvery: const Duration(minutes: 1),
        askEachLoad: true,
      );
      expect(location.requests, 1, reason: 'asked once at launch');
      expect(startup.fix.value?.lat, 28.05, reason: 'the dot');
      expect(fakes.opened.map((o) => o.$1), ['live://KTBW/N0Q']);

      // Refreshes come without asking, though the query still says "prompt".
      location.statusValue = LocationStatus.denied;
      location.fix = jacksonville;
      await tester.pump(const Duration(minutes: 1));
      await settle(tester);
      expect(location.requests, 1);
      expect(startup.fix.value?.lat, 30.33);

      // Refused for this load only (the query still says "prompt"), or no fix:
      // still opted in, asked again next load.
      await boot(
        tester,
        saved: optedIn,
        loc: _RefusingLocation(lasting: false),
        askEachLoad: true,
      );
      expect(location.requests, 1);
      expect(startup.fix.value, isNull);
      expect(store.values['v1.locationOptIn'], 'yes');

      // Refused for good: opted out, and the next load does not ask.
      await boot(
        tester,
        saved: optedIn,
        loc: _RefusingLocation(lasting: true),
        askEachLoad: true,
      );
      expect(location.requests, 1);
      expect(startup.fix.value, isNull);
      expect(store.values['v1.locationOptIn'], 'no');
      await boot(
        tester,
        saved: {...optedIn, 'v1.locationOptIn': 'no'},
        loc: FakeLocationService(
          statusValue: LocationStatus.denied,
          fix: tampa,
        ),
        askEachLoad: true,
      );
      expect((location.requests, location.currents), (0, 0));

      // Not opted in (never said yes): never asked.
      await boot(
        tester,
        saved: {'v1.site': 'KTBW'},
        loc: FakeLocationService(
          statusValue: LocationStatus.denied,
          fix: tampa,
        ),
        askEachLoad: true,
      );
      expect((location.requests, location.currents), (0, 0));
    },
  );

  testWidgets('300 km away, a location-chosen radar switches, with Undo', (
    tester,
  ) async {
    await relaunch(tester, SiteChosenBy.location, jacksonville);
    expect(startup.autoSwitched, (to: 'KJAX', from: 'KTBW'));
    expect(fakes.opened.last.$1, 'live://KJAX/N0Q');
    await fakes.send(tester, 'live://KJAX/N0Q', window(0, 3));
    expect(store.values['v1.site'], 'KJAX');
    expect(store.values['v1.siteChosenBy'], 'location');

    startup.undoAutoSwitch();
    expect(startup.autoSwitched, isNull);
    expect(fakes.opened.last.$1, 'live://KTBW/N0Q');
    await fakes.send(tester, 'live://KTBW/N0Q', window(0, 3));
    expect(store.values['v1.site'], 'KTBW');
    expect(
      store.values['v1.siteChosenBy'],
      'manual',
      reason: 'location stops overriding it',
    );
  });

  testWidgets(
    'a manual radar is only suggested; Not now holds until a 100 km move',
    (tester) async {
      await relaunch(
        tester,
        SiteChosenBy.manual,
        jacksonville,
        refreshEvery: const Duration(hours: 5),
      );
      expect(startup.autoSwitched, isNull);
      expect(startup.suggestion?.icao, 'KJAX');
      expect(startup.suggestion!.km, closeTo(22, 10));
      expect(fakes.opened.length, 1, reason: 'no switch');

      startup.dismissSuggestion();
      expect(startup.suggestion, isNull);
      await settle(tester);
      expect(store.values['v1.dismissedSuggestion'], startsWith('KJAX|30.33'));

      // 40 km on: still quiet.
      location.fix = const Fix(lat: 30.69, lon: -81.66);
      await startup.refreshFix();
      expect(startup.suggestion, isNull);
      // 110 km from where it was dismissed: suggested again.
      location.fix = const Fix(lat: 31.32, lon: -81.66);
      await startup.refreshFix();
      expect(startup.suggestion?.icao, 'KJAX');

      // Switch: shown, and now chosen by location.
      startup.acceptSuggestion();
      await fakes.send(tester, 'live://KJAX/N0Q', window(0, 3));
      expect(
        (store.values['v1.site'], store.values['v1.siteChosenBy']),
        ('KJAX', 'location'),
      );
    },
  );

  testWidgets('a nearer radar by under 50 km changes nothing', (tester) async {
    // KMLB is ~20 km closer than KTBW here.
    await relaunch(
      tester,
      SiteChosenBy.location,
      const Fix(lat: 28.0, lon: -81.45),
    );
    expect((startup.autoSwitched, startup.suggestion), (null, null));
    expect(fakes.opened.length, 1);
  });

  testWidgets('every 15 min the fix is refreshed and the rule applied', (
    tester,
  ) async {
    await relaunch(tester, SiteChosenBy.manual, tampa);
    expect(location.currents, 1);
    location.fix = jacksonville;
    await tester.pump(const Duration(minutes: 14));
    expect(startup.suggestion, isNull);
    await tester.pump(const Duration(minutes: 1));
    await settle(tester);
    expect(location.currents, 2);
    expect(startup.suggestion?.icao, 'KJAX');
  });

  testWidgets('resuming refreshes a fix more than 15 min old', (tester) async {
    await relaunch(
      tester,
      SiteChosenBy.manual,
      tampa,
      refreshEvery: const Duration(hours: 5),
    );
    startup.onResumed();
    await settle(tester);
    expect(location.currents, 1, reason: 'fresh enough');
    location.fix = jacksonville;
    await tester.pump(const Duration(minutes: 16));
    startup.onResumed();
    await settle(tester);
    expect(location.currents, 2);
    expect(startup.suggestion?.icao, 'KJAX');
  });

  testWidgets('every switch is remembered, with the recents', (tester) async {
    await boot(tester);
    startup.chooseSite('KTLX');
    await fakes.send(tester, 'live://KTLX/N0Q', window(0, 3));
    startup.sources!.selectSite('KJAX'); // a pip on the map
    await fakes.send(tester, 'live://KJAX/N0Q', window(0, 3));
    final prefs = AppPrefs(store);
    await prefs.load();
    expect(
      (prefs.site, prefs.product, prefs.siteChosenBy),
      ('KJAX', 'N0Q', SiteChosenBy.manual),
    );
    expect(prefs.recentSites, ['KJAX', 'KTLX']);
  });
}

/// The web's refusal: [request] reports `deniedForever` (geolocator_web's
/// answer to any error); the permission query says whether it lasts.
class _RefusingLocation extends FakeLocationService {
  _RefusingLocation({required bool lasting})
    : _after = lasting ? LocationStatus.deniedForever : LocationStatus.denied,
      super(statusValue: LocationStatus.denied, fix: tampa);

  final LocationStatus _after;

  @override
  Future<LocationStatus> request() async {
    requests++;
    statusValue = _after;
    return LocationStatus.deniedForever;
  }
}
