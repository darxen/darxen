import 'package:clock/clock.dart';
import 'package:darxen/src/rust/api/annotation.dart' show FrameCut;
import 'package:darxen/src/rust/api/live.dart';
import 'package:darxen/src/rust/api/products.dart';
import 'package:darxen/widgets/radar_source_controller.dart';
import 'package:flutter_test/flutter_test.dart';

import 'fake_catalog.dart';
import 'product_switch_test.dart' show uriForSite;
import 'site_switch_test.dart' show FakeSources;

const _day = 24 * 3600;

int _now() => clock.now().millisecondsSinceEpoch ~/ 1000;

/// [n] scans [gap] s apart, the newest at [newest], with paths [prefix]0….
List<LiveFrameInfo> scans(
  String prefix,
  int newest, {
  int n = 4,
  int gap = 300,
}) => [
  for (var i = 0; i < n; i++)
    LiveFrameInfo(
      path: '$prefix$i',
      scanTimeEpoch: newest - gap * (n - 1 - i),
      seq: i,
      cut: FrameCut.unknown,
      sailsIndex: 0,
    ),
];

void main() {
  late FakeSources fakes;
  late RadarSourceController sources;

  /// KTBW reflectivity on screen, its newest scan at [newest] (now by
  /// default), listed.
  Future<void> start(
    WidgetTester tester, {
    int? newest,
    int gap = 300,
    String uri = 'live://KTBW/N0Q',
  }) async {
    fakes = FakeSources();
    sources = RadarSourceController(
      uri,
      open: fakes.open,
      uriForSite: uriForSite,
      catalog: FakeCatalog(),
    );
    addTearDown(sources.dispose);
    await fakes.send(tester, uri, scans('q', newest ?? _now(), gap: gap));
    expect(sources.radarCleared, isFalse);
  }

  test('the cadence is the clamped median of the newest scan gaps', () {
    expect(scanCadenceSeconds(scans('f', 10000, n: 8, gap: 63)), 63);
    expect(
      scanCadenceSeconds(scans('f', 10000, n: 8, gap: 20)),
      60,
      reason: 'floor',
    );
    expect(
      scanCadenceSeconds(scans('f', 10000, n: 8, gap: 1200)),
      720,
      reason: 'ceiling',
    );
    expect(
      scanCadenceSeconds(scans('f', 10000, n: 1)),
      300,
      reason: 'one scan: the default',
    );
    expect(scanCadenceSeconds(const []), 300);
  });

  testWidgets('a cached window within three scans is shown at once', (
    tester,
  ) async {
    await start(tester);
    sources.selectProduct(Family.velocity);
    // Two scans behind: from the cache, before any listing.
    await fakes.send(
      tester,
      'live://KTBW/N0U',
      scans('u', _now() - 600),
      listed: false,
    );
    expect(sources.activeUri, 'live://KTBW/N0U');
    expect(sources.radarCleared, isFalse);
  });

  testWidgets(
    'a days-old cached window clears the radar until a listing brings fresh frames',
    (tester) async {
      await start(tester);
      final reflectivity = sources.active;
      sources.selectProduct(Family.velocity);
      await fakes.send(
        tester,
        'live://KTBW/N0U',
        scans('old', _now() - 2 * _day),
        listed: false,
      );
      expect(sources.radarCleared, isTrue);
      expect(sources.active, same(reflectivity), reason: 'not replaced yet');
      expect(sources.status, (text: 'Loading Velocity ~0.5°…', error: false));

      await fakes.send(tester, 'live://KTBW/N0U', scans('u', _now()));
      expect(sources.activeUri, 'live://KTBW/N0U');
      expect(sources.radarCleared, isFalse);
      expect(sources.status, isNull);
    },
  );

  testWidgets(
    'a listing that is still old is shown, with the stale-tilt note',
    (tester) async {
      await start(tester);
      sources.selectProduct(Family.velocity);
      await fakes.send(
        tester,
        'live://KTBW/N0U',
        scans('old', _now() - 2 * _day),
        listed: false,
      );
      expect(sources.radarCleared, isTrue);
      await fakes.send(
        tester,
        'live://KTBW/N0U',
        scans('old', _now() - 2 * _day),
      );
      expect(sources.activeUri, 'live://KTBW/N0U');
      expect(sources.radarCleared, isFalse);
      expect(sources.status?.text, startsWith('No recent scans at this tilt'));
    },
  );

  testWidgets('offline before any listing: the cached frames are shown', (
    tester,
  ) async {
    await start(tester);
    sources.selectProduct(Family.velocity);
    await fakes.send(
      tester,
      'live://KTBW/N0U',
      scans('old', _now() - 2 * _day),
      listed: false,
      offline: true,
    );
    expect(sources.activeUri, 'live://KTBW/N0U');
    expect(sources.radarCleared, isFalse);
  });

  testWidgets('10 s without a listing: the cached frames are shown', (
    tester,
  ) async {
    await start(tester);
    sources.selectProduct(Family.velocity);
    await fakes.send(
      tester,
      'live://KTBW/N0U',
      scans('old', _now() - 2 * _day),
      listed: false,
    );
    await tester.pump(const Duration(seconds: 9));
    expect(sources.radarCleared, isTrue);
    await tester.pump(const Duration(seconds: 1));
    expect(sources.activeUri, 'live://KTBW/N0U');
    expect(sources.radarCleared, isFalse);
  });

  testWidgets("a TDWR's one-minute cadence makes three scans three minutes", (
    tester,
  ) async {
    await start(tester, uri: 'live://TTPA/TZL', gap: 63);
    sources.selectProduct(Family.velocity);
    await fakes.send(
      tester,
      'live://TTPA/TV0',
      scans('v', _now() - 4 * 60),
      listed: false,
    );
    expect(sources.radarCleared, isTrue, reason: '4 min behind is 4 scans');
    sources.selectProduct(Family.reflectivity);
    sources.selectProduct(Family.velocity);
    await fakes.send(
      tester,
      'live://TTPA/TV0',
      scans('v', _now() - 3 * 60),
      listed: false,
    );
    expect(sources.radarCleared, isFalse);
    expect(sources.activeUri, 'live://TTPA/TV0');
  });

  testWidgets('switching back to the warm product is not gated', (
    tester,
  ) async {
    // Reflectivity two days old (listed: that is what the server has).
    await start(tester, newest: _now() - 2 * _day);
    sources.selectProduct(Family.velocity);
    await fakes.send(tester, 'live://KTBW/N0U', scans('u', _now()));
    sources.previousProduct();
    expect(sources.activeUri, 'live://KTBW/N0Q', reason: 'at once');
    expect(sources.radarCleared, isFalse);
  });

  testWidgets(
    'a cold launch with a stale cache shows the map only until the first listing',
    (tester) async {
      fakes = FakeSources();
      sources = RadarSourceController(
        'live://KTBW/N0Q',
        open: fakes.open,
        uriForSite: uriForSite,
        catalog: FakeCatalog(),
      );
      addTearDown(sources.dispose);
      expect(
        sources.radarCleared,
        isFalse,
        reason: 'nothing to show yet anyway',
      );
      await fakes.send(
        tester,
        'live://KTBW/N0Q',
        scans('old', _now() - _day),
        listed: false,
      );
      expect(
        sources.active?.frames,
        isNotEmpty,
        reason: 'the map comes from them',
      );
      expect(sources.radarCleared, isTrue);
      expect(sources.status, (
        text: 'Loading KTBW Reflectivity ~0.5°…',
        error: false,
      ));
      await fakes.send(tester, 'live://KTBW/N0Q', scans('q', _now()));
      expect(sources.radarCleared, isFalse);
      expect(sources.status, isNull);

      // Fresh in the cache: shown straight away.
      final again = RadarSourceController(
        'live://KTBW/N0U',
        open: fakes.open,
        uriForSite: uriForSite,
        catalog: FakeCatalog(),
      );
      addTearDown(again.dispose);
      fakes.streams['live://KTBW/N0U']!.add(
        LiveUpdate(
          noFrames: false,
          site: 'KTBW',
          product: 'N0U',
          frames: scans('u', _now() - 300),
          newFrames: 0,
          nextCheckEpoch: 0,
          transport: 'HTTPS',
          transportFallback: false,
          offline: false,
        ),
      );
      await tester.pump();
      expect(again.radarCleared, isFalse);
    },
  );

  testWidgets(
    'a site switch to a stale cache clears the radar while switching',
    (tester) async {
      await start(tester);
      sources.selectSite('KJAX');
      await fakes.send(
        tester,
        'live://KJAX/N0Q',
        scans('old', _now() - 3 * _day),
        listed: false,
      );
      expect(sources.radarCleared, isTrue);
      expect(sources.activeSite, 'KTBW');
      expect(sources.status, (text: 'Switching to KJAX…', error: false));
      await fakes.send(tester, 'live://KJAX/N0Q', scans('j', _now()));
      expect(sources.activeSite, 'KJAX');
      expect(sources.radarCleared, isFalse);
    },
  );

  testWidgets('selecting what is shown cancels a held switch', (tester) async {
    await start(tester);
    sources.selectProduct(Family.velocity);
    await fakes.send(
      tester,
      'live://KTBW/N0U',
      scans('old', _now() - 2 * _day),
      listed: false,
    );
    expect(sources.radarCleared, isTrue);
    sources.selectProduct(Family.reflectivity);
    expect(sources.radarCleared, isFalse);
    expect(fakes.disposed, ['live://KTBW/N0U']);
  });
}
