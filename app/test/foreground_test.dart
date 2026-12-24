import 'package:darxen/main.dart';
import 'package:darxen/src/app_prefs.dart';
import 'package:darxen/src/site_status.dart';
import 'package:darxen/widgets/radar_source_controller.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'fake_catalog.dart';
import 'fake_startup.dart';
import 'live_radar_controller_test.dart' show testAnnotationConfig;
import 'site_status_test.dart' show FakeStatusApi;
import 'site_switch_test.dart' show FakeSources;

/// Out of sight, the live watches stop polling; back in view, they catch up.
void main() {
  test('the sources pause their watches, and open new ones paused', () {
    final fakes = FakeSources();
    final sources = RadarSourceController(
      'live://KTBW/N0Q',
      open: fakes.open,
      uriForSite: FakeSources.uriFor,
      catalog: FakeCatalog(),
    );
    addTearDown(sources.dispose);
    expect(fakes.paused, isEmpty, reason: 'in view: never paused');

    sources.setForeground(false);
    expect(fakes.paused, {'live://KTBW/N0Q': true});

    sources.selectSite('KJAX');
    expect(fakes.paused['live://KJAX/N0Q'], isTrue, reason: 'opened paused');

    sources.setForeground(true);
    expect(fakes.paused, {'live://KTBW/N0Q': false, 'live://KJAX/N0Q': false});
  });

  testWidgets('the app pauses them when hidden and resumes them when shown', (
    tester,
  ) async {
    final fakes = FakeSources();
    await tester.pumpWidget(
      MaterialApp(
        home: AppFrame(
          child: RadarHome(
            config: ValueNotifier(testAnnotationConfig),
            open: fakes.open,
            uriForSite: FakeSources.uriFor,
            catalog: FakeCatalog(),
            prefs: AppPrefs(
              MemoryStore({
                'v1.site': 'KTBW',
                'v1.product': 'N0Q',
                'v1.siteChosenBy': 'manual',
              }),
            ),
            location: FakeLocationService(),
            directory: FakeSiteDirectory(),
          ),
        ),
      ),
    );
    for (var i = 0; i < 4; i++) {
      await tester.pump();
    }
    const uri = 'live://KTBW/N0Q';
    expect(fakes.opened.map((o) => o.$1), [uri]);

    // An unfocused desktop window is still shown: no pause.
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.inactive);
    expect(fakes.paused[uri], isNull);

    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.hidden);
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.paused);
    expect(fakes.paused[uri], isTrue);

    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.hidden);
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.inactive);
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);
    expect(fakes.paused[uri], isFalse);
  });

  // Until its first scan is shown: integration_test/startup_test.dart.
  group('the notices wait for the radar', () {
    late FakeSources fakes;
    late FakeStatusApi api;
    late SiteStatusFeed feed;

    setUp(() {
      fakes = FakeSources();
      api = FakeStatusApi();
      feed = SiteStatusFeed(api: api);
    });

    Future<void> open(WidgetTester tester, {String? site}) async {
      await tester.pumpWidget(
        MaterialApp(
          home: AppFrame(
            child: RadarHome(
              config: ValueNotifier(testAnnotationConfig),
              open: fakes.open,
              uriForSite: FakeSources.uriFor,
              catalog: FakeCatalog(),
              prefs: AppPrefs(
                MemoryStore({
                  'v1.site': ?site,
                  if (site != null) 'v1.siteChosenBy': 'manual',
                }),
              ),
              location: FakeLocationService(),
              directory: FakeSiteDirectory(),
              siteStatus: feed,
            ),
          ),
        ),
      );
      for (var i = 0; i < 4; i++) {
        await tester.pump();
      }
    }

    testWidgets('no longer than 5 s', (tester) async {
      await open(tester, site: 'KTBW');
      await tester.pump(const Duration(seconds: 4));
      expect(api.indexCalls, 0);
      await tester.pump(const Duration(seconds: 1));
      expect(api.indexCalls, 1);
      expect(api.asked, ['KTBW']);
      feed.dispose();
    });

    testWidgets('and not at all on the national map', (tester) async {
      await open(tester);
      expect(api.indexCalls, 1);
      expect(api.asked, isEmpty);
      feed.dispose();
    });
  });
}
