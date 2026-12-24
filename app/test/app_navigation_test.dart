import 'dart:convert';

import 'package:darxen/main.dart' show darxenTheme;
import 'package:darxen/src/app_navigation.dart';
import 'package:darxen/src/app_prefs.dart';
import 'package:darxen/src/location_service.dart';
import 'package:darxen/src/rust/api/products.dart';
import 'package:darxen/src/startup_controller.dart';
import 'package:darxen/widgets/product_toolbar.dart';
import 'package:darxen/widgets/radar_chooser.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:package_info_plus/package_info_plus.dart';

import 'fake_catalog.dart';
import 'fake_startup.dart';
import 'radar_loop_player_test.dart' show window;
import 'site_switch_test.dart' show FakeSources;

/// A browser tab's history, as `MultiEntriesBrowserHistory` drives it.
class FakeBrowser extends RouteInformationProvider with ChangeNotifier {
  FakeBrowser(String address) : entries = [(address, null)];

  /// Address, and state as JSON.
  final List<(String, String?)> entries;
  int position = 0;

  /// Went back past the first entry: to the previous website, or nowhere if
  /// there was none.
  bool left = false;

  String get address => entries[position].$1;
  List<String> get addresses => [for (final e in entries) e.$1];

  @override
  RouteInformation get value {
    final (address, state) = entries[position];
    return RouteInformation(
      uri: Uri.parse(address),
      // Numbers come back from JavaScript as doubles.
      state: state == null
          ? null
          : jsonDecode(state, reviver: (_, v) => v is int ? v.toDouble() : v),
    );
  }

  @override
  void routerReportsNewRouteInformation(
    RouteInformation route, {
    RouteInformationReportingType type = RouteInformationReportingType.none,
  }) {
    final entry = ('${route.uri}', jsonEncode(route.state));
    switch (type) {
      case RouteInformationReportingType.neglect:
        entries[position] = entry;
      case RouteInformationReportingType.navigate:
        entries.removeRange(++position, entries.length);
        entries.add(entry);
      case RouteInformationReportingType.none:
        fail('the browser would have to guess');
    }
  }

  /// Android gives the running app a link.
  void open(String link) {
    entries.removeRange(++position, entries.length);
    entries.add((link, null));
    notifyListeners();
  }

  void go(int delta) {
    final to = position + delta;
    if (to < 0) left = true;
    if (to < 0 || to >= entries.length) return;
    position = to;
    notifyListeners();
  }
}

/// `RadarHome`'s part in this, without its map (which needs the bridge).
class TestHome extends StatefulWidget {
  const TestHome({super.key, required this.navigation, required this.startup});

  final AppNavigation navigation;
  final StartupController startup;

  @override
  State<TestHome> createState() => _TestHomeState();
}

class _TestHomeState extends State<TestHome> {
  @override
  void initState() {
    super.initState();
    widget.startup.start(opening: widget.navigation.opening);
    widget.navigation.attach(widget.startup);
  }

  @override
  void dispose() {
    widget.navigation.detach();
    widget.startup.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) =>
      const Scaffold(body: Center(child: AppMenu()));
}

const jacksonville = Fix(lat: 30.33, lon: -81.66);

void main() {
  late FakeBrowser browser;
  late FakeSources fakes;
  late MemoryStore store;
  late AppNavigation navigation;

  setUp(
    () => PackageInfo.setMockInitialValues(
      appName: 'Darxen',
      packageName: 'org.darxen',
      version: '0.1.0',
      buildNumber: '1',
      buildSignature: '',
    ),
  );

  Future<void> settle(WidgetTester tester) async {
    for (var i = 0; i < 6; i++) {
      await tester.pump(const Duration(milliseconds: 100));
    }
  }

  Future<void> boot(
    WidgetTester tester,
    String address, {
    Map<String, String> saved = const {},
    FakeLocationService? location,
    FakeBrowser? reload,
  }) async {
    browser = reload ?? FakeBrowser(address);
    fakes = FakeSources();
    if (reload == null) store = MemoryStore({...saved});
    navigation = AppNavigation(provider: browser, go: browser.go);
    navigation.radar = TestHome(
      key: UniqueKey(),
      navigation: navigation,
      startup: StartupController(
        prefs: AppPrefs(store),
        location: location ?? FakeLocationService(),
        directory: FakeSiteDirectory(),
        open: fakes.open,
        uriForSite: FakeSources.uriFor,
        catalog: FakeCatalog(),
      ),
    );
    await tester.pumpWidget(
      MaterialApp.router(
        key: UniqueKey(),
        routeInformationProvider: browser,
        routeInformationParser: const HistoryEntryParser(),
        routerDelegate: navigation,
        theme: darxenTheme,
      ),
    );
    await settle(tester);
    final made = navigation;
    addTearDown(() async {
      await tester.pumpWidget(const SizedBox());
      made.dispose();
    });
  }

  const ktbw = {
    'v1.site': 'KTBW',
    'v1.product': 'N0Q',
    'v1.siteChosenBy': 'manual',
  };

  StartupController startup(WidgetTester tester) => tester
      .widget<TestHome>(find.byType(TestHome, skipOffstage: false))
      .startup;
  String? shown(WidgetTester tester) => startup(tester).sources?.selectedSite;

  Future<void> pick(WidgetTester tester, String icao) async {
    startup(tester).chooseSite(icao);
    await settle(tester);
  }

  Future<void> about(WidgetTester tester) async {
    navigation.openAbout();
    await settle(tester);
  }

  Future<void> go(WidgetTester tester, int delta) async {
    browser.go(delta);
    await settle(tester);
  }

  /// A sheet of the app's sort.
  Future<void> sheet(WidgetTester tester, {bool dialog = false}) async {
    final context = tester.element(find.byType(TestHome));
    dialog
        ? showDialog<void>(
            context: context,
            builder: (_) => const Center(child: Text('sheet')),
          ).ignore()
        : showModalBottomSheet<void>(
            context: context,
            builder: (_) => const SizedBox(height: 100, child: Text('sheet')),
          ).ignore();
    await settle(tester);
    expect(find.text('sheet'), findsOneWidget);
  }

  Future<void> tapAway(WidgetTester tester) async {
    await tester.tapAt(const Offset(400, 80));
    await settle(tester);
    expect(find.text('sheet'), findsNothing);
  }

  testWidgets('the remembered radar is written over `/`', (tester) async {
    await boot(tester, '/', saved: ktbw);
    expect(browser.addresses, ['/KTBW/N0Q']);
    expect(navigation.title.value, 'KTBW Reflectivity 0.5° · Darxen');
  });

  testWidgets('picking radars adds entries; products and tilts replace', (
    tester,
  ) async {
    await boot(tester, '/', saved: ktbw);
    await pick(tester, 'KTLX');
    expect(browser.addresses, ['/KTBW/N0Q', '/KTLX/N0Q']);
    final sources = startup(tester).sources!;
    sources.selectProduct(Family.velocity);
    await settle(tester);
    expect(browser.addresses, ['/KTBW/N0Q', '/KTLX/N0U']);
    sources.selectTilt('1');
    await settle(tester);
    expect(browser.addresses, ['/KTBW/N0Q', '/KTLX/N1U']);
    sources.setHd(true);
    await settle(tester);
    expect(sources.selectedIsHd, isTrue);
    expect(browser.addresses, ['/KTBW/N0Q', '/KTLX/N1U'], reason: 'not N1G');
  });

  testWidgets('Back and Forward through radars, About and the licenses', (
    tester,
  ) async {
    await boot(tester, '/', saved: ktbw);
    await pick(tester, 'KTLX');
    await pick(tester, 'KJAX');
    await about(tester);
    expect(navigation.title.value, 'About · Darxen');
    navigation.openLicenses();
    await settle(tester);
    expect(browser.addresses, [
      '/KTBW/N0Q',
      '/KTLX/N0Q',
      '/KJAX/N0Q',
      '/about',
      '/about/licenses',
    ]);
    expect(find.byType(LicensePage), findsOneWidget);
    await go(tester, -1);
    expect(find.byType(LicensePage), findsNothing);
    expect(find.text('About Darxen'), findsOneWidget);
    await go(tester, -1);
    expect(find.text('About Darxen'), findsNothing);
    expect(shown(tester), 'KJAX');
    await go(tester, -1);
    expect(shown(tester), 'KTLX');
    await go(tester, -1);
    expect(shown(tester), 'KTBW');
    expect(navigation.title.value, startsWith('KTBW'));
    expect(browser.left, isFalse);
    await go(tester, -1);
    expect(browser.left, isTrue);

    await go(tester, 1);
    expect(shown(tester), 'KTLX');
    await go(tester, 1);
    expect(shown(tester), 'KJAX');
    await go(tester, 1);
    expect(find.text('About Darxen'), findsOneWidget);
    await go(tester, 1);
    expect(find.byType(LicensePage), findsOneWidget);
    expect(browser.entries, hasLength(5), reason: 'nothing added on the way');
  });

  testWidgets('Back to the national map', (tester) async {
    await boot(tester, '/');
    expect(browser.addresses, ['/']);
    expect(startup(tester).showWelcome, isTrue);
    await pick(tester, 'KTLX');
    await fakes.send(tester, 'live://KTLX/N0Q', window(0, 3));
    await settle(tester);
    expect(startup(tester).showWelcome, isFalse);
    expect(browser.addresses, ['/', '/KTLX/N0Q']);
    await go(tester, -1);
    expect(startup(tester).showWelcome, isTrue);
    expect(shown(tester), isNull);
    expect(fakes.disposed, contains('live://KTLX/N0Q'));
    expect(navigation.title.value, 'Darxen');
    expect(store.values['v1.site'], 'KTLX', reason: 'still remembered');
    await go(tester, 1);
    expect(shown(tester), 'KTLX');
    // The new sources are followed too.
    startup(tester).sources!.selectProduct(Family.velocity);
    await settle(tester);
    expect(browser.addresses, ['/', '/KTLX/N0U']);
  });

  group('pages closed in the app', () {
    testWidgets("About's arrow: Back skips the entry it left", (tester) async {
      await boot(tester, '/', saved: ktbw);
      await pick(tester, 'KTLX');
      await about(tester);
      navigation.openLicenses();
      await settle(tester);
      // The system's Back, and the pages' arrows, pop the Navigator.
      await tester.binding.handlePopRoute();
      await settle(tester);
      expect(find.text('About Darxen'), findsOneWidget);
      expect(browser.address, '/about');
      await tester.binding.handlePopRoute();
      await settle(tester);
      expect(find.text('About Darxen'), findsNothing);
      expect(browser.address, '/KTLX/N0Q');
      await go(tester, -1);
      expect(shown(tester), 'KTBW');
      expect(browser.position, 0);
    });

    testWidgets('opened at /about, its arrow goes to the radar', (
      tester,
    ) async {
      await boot(tester, '/about', saved: ktbw);
      expect(find.text('About Darxen'), findsOneWidget);
      expect(browser.addresses, ['/about']);
      await tester.binding.handlePopRoute();
      await settle(tester);
      expect(browser.addresses, ['/KTBW/N0Q']);
      await pick(tester, 'KTLX');
      expect(browser.addresses, ['/KTBW/N0Q', '/KTLX/N0Q']);
    });

    testWidgets('with nowhere to step to, the address is right', (
      tester,
    ) async {
      await boot(tester, '/', saved: ktbw);
      await about(tester);
      navigation.openLicenses();
      await settle(tester);
      await tester.binding.handlePopRoute();
      await settle(tester);
      await tester.binding.handlePopRoute();
      await settle(tester);
      await go(tester, -1); // the browser has nothing before the app
      expect(browser.left, isTrue);
      expect(browser.address, '/KTBW/N0Q');
      await pick(tester, 'KTLX');
      await go(tester, -1);
      expect(shown(tester), 'KTBW');
    });
  });

  group('sheets', () {
    for (final dialog in [false, true]) {
      testWidgets('Back closes a ${dialog ? 'dialog' : 'sheet'}', (
        tester,
      ) async {
        await boot(tester, '/', saved: ktbw);
        await pick(tester, 'KTLX');
        await sheet(tester, dialog: dialog);
        expect(browser.addresses, ['/KTBW/N0Q', '/KTLX/N0Q', '/KTLX/N0Q']);
        await go(tester, -1);
        expect(find.text('sheet'), findsNothing);
        expect(shown(tester), 'KTLX');
        expect(browser.position, 1);
        await go(tester, 1);
        expect(find.text('sheet'), findsNothing);
        expect(shown(tester), 'KTLX');
        await go(tester, -1);
        expect(shown(tester), 'KTBW', reason: 'no press does nothing');
      });
    }

    testWidgets('tapped away: the next page takes its entry', (tester) async {
      await boot(tester, '/', saved: ktbw);
      await sheet(tester);
      await tapAway(tester);
      expect(browser.entries, hasLength(2));
      await about(tester);
      expect(browser.addresses, ['/KTBW/N0Q', '/about']);
      await go(tester, -1);
      expect(find.text('About Darxen'), findsNothing);
      expect(browser.position, 0);
      expect(browser.left, isFalse);
    });

    testWidgets('tapped away: Back steps past its entry', (tester) async {
      await boot(tester, '/', saved: ktbw);
      await pick(tester, 'KTLX');
      await sheet(tester);
      await tapAway(tester);
      await go(tester, -1);
      expect(shown(tester), 'KTBW');
      expect(browser.position, 0);
    });

    testWidgets('a product picked after one closes is kept', (tester) async {
      await boot(tester, '/', saved: ktbw);
      await sheet(tester);
      await tapAway(tester);
      startup(tester).sources!.selectProduct(Family.velocity);
      await settle(tester);
      await pick(tester, 'KTLX');
      await go(tester, -1);
      expect(shown(tester), 'KTBW');
      expect(browser.address, '/KTBW/N0U');
    });

    testWidgets('one over another: Back closes them in turn', (tester) async {
      await boot(tester, '/', saved: ktbw);
      await sheet(tester);
      showDialog<void>(
        context: tester.element(find.text('sheet')),
        builder: (_) => const Center(child: Text('dialog')),
      ).ignore();
      await settle(tester);
      await go(tester, -1);
      expect(find.text('dialog'), findsNothing);
      expect(find.text('sheet'), findsOneWidget);
      await go(tester, -1);
      expect(find.text('sheet'), findsNothing);
      expect(browser.left, isFalse);
    });

    testWidgets('the chooser: its radar takes the entry', (tester) async {
      await boot(tester, '/', saved: ktbw);
      final home = startup(tester);
      showRadarChooser(
        tester.element(find.byType(TestHome)),
        directory: FakeSiteDirectory(),
        recentSites: const [],
      ).then((icao) => home.chooseSite(icao!)).ignore();
      await settle(tester);
      expect(browser.entries, hasLength(2));
      await tester.enterText(find.byType(TextField), 'KTLX');
      await settle(tester);
      await tester.sendKeyEvent(LogicalKeyboardKey.enter);
      await settle(tester);
      expect(shown(tester), 'KTLX');
      expect(browser.addresses, ['/KTBW/N0Q', '/KTLX/N0Q']);
      await go(tester, -1);
      expect(shown(tester), 'KTBW');
    });

    testWidgets("a reload doesn't bring one back", (tester) async {
      await boot(tester, '/', saved: ktbw);
      await pick(tester, 'KTLX');
      await sheet(tester);
      await boot(tester, '', reload: browser);
      expect(find.text('sheet'), findsNothing);
      expect(shown(tester), 'KTLX');
      await go(tester, -1);
      expect(shown(tester), 'KTBW');
      expect(browser.position, 0);
    });

    testWidgets('Back closes a menu and still goes back', (tester) async {
      await boot(tester, '/', saved: ktbw);
      await pick(tester, 'KTLX');
      showMenu<int>(
        context: tester.element(find.byType(TestHome)),
        position: RelativeRect.fill,
        items: const [PopupMenuItem(value: 1, child: Text('menu'))],
      ).ignore();
      await settle(tester);
      expect(browser.entries, hasLength(2));
      await go(tester, -1);
      expect(find.text('menu'), findsNothing);
      expect(shown(tester), 'KTBW');
    });
  });

  group('links', () {
    testWidgets('case, HD names and junk are corrected in place', (
      tester,
    ) async {
      for (final (from, to) in [
        ('/ktlx/n0u', '/KTLX/N0U'),
        ('/KTLX/N0B', '/KTLX/N0Q'),
        ('/KTLX/N1G', '/KTLX/N1U'),
        ('/KTLX/ZZZ', '/KTLX/N0Q'),
        ('/TTPA/N0Q', '/TTPA/TZL'),
        ('/KTLX', '/KTLX/N0U'), // the remembered product
        ('/TTPA', '/TTPA/TZL'), // which it doesn't have
      ]) {
        await boot(tester, from, saved: {...ktbw, 'v1.product': 'N0U'});
        expect(browser.addresses, [to], reason: from);
        expect(startup(tester).sources!.hd, isFalse);
      }
    });

    testWidgets('an unknown radar: the national map, and why', (tester) async {
      await boot(tester, '/KXYZ/N0Q', saved: ktbw);
      expect(browser.addresses, ['/']);
      expect(startup(tester).takeLinkProblem(), "There's no radar called KXYZ");
      expect(startup(tester).takeLinkProblem(), isNull, reason: 'said once');
      expect(startup(tester).showWelcome, isTrue);
      expect(store.values['v1.site'], 'KTBW');
    });

    testWidgets("someone else's radar changes nothing remembered", (
      tester,
    ) async {
      final saved = {
        ...ktbw,
        'v1.siteChosenBy': 'location',
        'v1.locationOptIn': 'yes',
      };
      await boot(
        tester,
        '/KTLX/N0U',
        saved: saved,
        location: FakeLocationService(
          statusValue: LocationStatus.granted,
          fix: jacksonville,
        ),
      );
      await fakes.send(tester, 'live://KTLX/N0U', window(0, 3));
      await startup(tester).refreshFix();
      startup(tester).sources!.selectProduct(Family.reflectivity);
      await settle(tester);
      await fakes.send(tester, 'live://KTLX/N0Q', window(0, 3));
      expect(shown(tester), 'KTLX');
      expect(startup(tester).fix.value, isNotNull);
      expect(startup(tester).suggestion, isNull);
      expect(startup(tester).autoSwitched, isNull);
      expect(store.values, saved);

      // Picked: remembered, and followed again. Not the link's radar, even
      // while it is still the one on screen.
      await pick(tester, 'KMLB');
      expect(store.values, saved);
      await fakes.send(tester, 'live://KMLB/N0Q', window(0, 3));
      expect(store.values['v1.site'], 'KMLB');
      expect(store.values['v1.siteChosenBy'], 'manual');
      await startup(tester).refreshFix();
      expect(startup(tester).suggestion?.icao, 'KJAX');
    });

    testWidgets("picking the link's own radar remembers it", (tester) async {
      await boot(tester, '/KTLX/N0Q', saved: ktbw);
      await fakes.send(tester, 'live://KTLX/N0Q', window(0, 3));
      expect(store.values['v1.site'], 'KTBW');
      await pick(tester, 'KTLX');
      expect(store.values['v1.site'], 'KTLX');
      expect(browser.addresses, ['/KTLX/N0Q']);
    });

    testWidgets('the remembered radar starts as ever: location moves it', (
      tester,
    ) async {
      await boot(
        tester,
        '/KTBW/N0U',
        saved: {
          ...ktbw,
          'v1.siteChosenBy': 'location',
          'v1.locationOptIn': 'yes',
        },
        location: FakeLocationService(
          statusValue: LocationStatus.granted,
          fix: jacksonville,
        ),
      );
      expect(store.values['v1.product'], 'N0U');
      expect(shown(tester), 'KJAX');
      expect(browser.addresses, ['/KJAX/N0U'], reason: 'replaced');
      await fakes.send(tester, 'live://KJAX/N0U', window(0, 3));
      expect(store.values['v1.siteChosenBy'], 'location');
      startup(tester).undoAutoSwitch();
      await settle(tester);
      expect(browser.addresses, ['/KTBW/N0U'], reason: 'as if it never had');
    });

    testWidgets('Copy link', (tester) async {
      String? copied;
      tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
        SystemChannels.platform,
        (call) async {
          if (call.method == 'Clipboard.setData')
            copied = (call.arguments as Map)['text'] as String;
          return null;
        },
      );
      addTearDown(
        () => tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
          SystemChannels.platform,
          null,
        ),
      );
      await boot(tester, '/KTLX/N0Q');
      await fakes.send(tester, 'live://KTLX/N0Q', window(0, 3));
      await tester.tap(find.byKey(const Key('appMenu')));
      await settle(tester);
      await tester.tap(find.byKey(const Key('copyLink')));
      await settle(tester);
      expect(copied, 'https://app.darxen.org/KTLX/N0Q');
      expect(find.text('Link copied'), findsOneWidget);
    });
  });

  group('Android gives the running app a link', () {
    Future<void> open(WidgetTester tester, String path) async {
      browser.open('https://app.darxen.org$path');
      await settle(tester);
    }

    testWidgets('its radar shows, as a visit', (tester) async {
      await boot(tester, '/', saved: ktbw);
      await open(tester, '/ktlx/n0q');
      expect(shown(tester), 'KTLX');
      expect(navigation.link.toString(), 'AppLocation(/KTLX/N0Q)');
      expect(store.values['v1.site'], 'KTBW');
      await open(tester, '/KTBW');
      expect(shown(tester), 'KTBW');
    });

    testWidgets('over an open sheet, or About', (tester) async {
      await boot(tester, '/', saved: ktbw);
      await sheet(tester);
      await open(tester, '/KTLX');
      expect(find.text('sheet'), findsNothing);
      expect(shown(tester), 'KTLX');
      await about(tester);
      await open(tester, '/KTBW');
      expect(find.text('About Darxen'), findsNothing);
      expect(shown(tester), 'KTBW');
      await about(tester);
      await open(tester, '/about');
      expect(find.text('About Darxen'), findsOneWidget);
    });

    testWidgets('one without a radar leaves the radar', (tester) async {
      await boot(tester, '/', saved: ktbw);
      await about(tester);
      await open(tester, '/');
      expect(find.text('About Darxen'), findsNothing);
      expect(shown(tester), 'KTBW');
      await open(tester, '');
      expect(shown(tester), 'KTBW');
    });

    testWidgets('that started it', (tester) async {
      await boot(tester, 'https://app.darxen.org/KTLX/N0Q', saved: ktbw);
      expect(shown(tester), 'KTLX');
      expect(store.values['v1.site'], 'KTBW');
    });
  });

  testWidgets(
    "Android: the back gesture closes About, and isn't taken on the radar",
    (tester) async {
      final handles = <bool>[];
      final messenger = tester.binding.defaultBinaryMessenger;
      messenger.setMockMethodCallHandler(SystemChannels.platform, (call) async {
        if (call.method == 'SystemNavigator.setFrameworkHandlesBack')
          handles.add(call.arguments as bool);
        return null;
      });
      addTearDown(
        () => messenger.setMockMethodCallHandler(SystemChannels.platform, null),
      );
      Future<void> gesture(String method, [Object? arguments]) =>
          messenger.handlePlatformMessage(
            'flutter/backgesture',
            const StandardMethodCodec().encodeMethodCall(
              MethodCall(method, arguments),
            ),
            (_) {},
          );
      Map<String, Object?> progress(double x, double p) => {
        'touchOffset': [x, 300.0],
        'progress': p,
        'swipeEdge': 0,
      };

      await boot(tester, '/', saved: ktbw);
      expect(await tester.binding.handlePopRoute(), isFalse, reason: 'leaves');
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);
      await about(tester);
      expect(handles.last, isTrue);
      await gesture('startBackGesture', progress(5, 0));
      await tester.pump();
      await gesture('updateBackGestureProgress', progress(150, 0.4));
      await tester.pump();
      expect(find.text('About Darxen'), findsOneWidget);
      expect(find.byType(TestHome), findsOneWidget, reason: 'peeks out');
      await gesture('commitBackGesture');
      await tester.pumpAndSettle();
      expect(find.text('About Darxen'), findsNothing);
      expect(navigation.link?.site, 'KTBW');
      expect(handles.last, isFalse);
      expect(await tester.binding.handlePopRoute(), isFalse);
    },
    variant: TargetPlatformVariant.only(TargetPlatform.android),
  );

  testWidgets('Back before the preferences are read waits for them', (
    tester,
  ) async {
    await boot(tester, '/', saved: ktbw);
    await pick(tester, 'KTLX');
    final before = browser;
    before.position = 1;
    await boot(tester, '', reload: before);
    expect(shown(tester), 'KTLX');
    await go(tester, -1);
    expect(shown(tester), 'KTBW');
  });
}
