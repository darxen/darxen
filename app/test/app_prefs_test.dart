import 'package:darxen/src/app_prefs.dart';
import 'package:flutter_test/flutter_test.dart';

/// A store that fails every call, as unavailable storage would.
class BrokenStore implements KeyValueStore {
  @override
  Future<String?> getString(String key) =>
      Future.error(StateError('no storage'));

  @override
  Future<void> setString(String key, String value) =>
      Future.error(StateError('no storage'));

  @override
  Future<void> remove(String key) => Future.error(StateError('no storage'));
}

void main() {
  test('every key round-trips', () async {
    final store = MemoryStore();
    final prefs = AppPrefs(store);
    await prefs.load();
    await prefs.setShown(
      site: 'ktbw',
      product: 'n0u',
      by: SiteChosenBy.location,
      at: (lat: 28.05, lon: -82.45),
    );
    await prefs.setShown(site: 'KJAX', product: 'N0Q');
    await prefs.setShown(site: 'KTBW', product: 'N0S');
    await prefs.setLocationOptIn(LocationOptIn.yes);
    await prefs.setDismissedSuggestion((
      icao: 'KMLB',
      at: (lat: 28.0, lon: -82.0),
    ));
    expect(prefs.desktopUpdates, isTrue, reason: 'on by default');
    await prefs.setDesktopUpdates(false);
    await prefs.setUpdateNoticeShown('0.1.2');
    expect(store.values.keys, everyElement(startsWith('v1.')));

    final again = AppPrefs(store);
    await again.load();
    expect(again.desktopUpdates, isFalse);
    expect(again.updateNoticeShown, '0.1.2');
    expect((again.site, again.product), ('KTBW', 'N0S'));
    expect(
      again.siteChosenBy,
      SiteChosenBy.location,
      reason: 'only an explicit choice changes it',
    );
    expect(again.siteChosenAt, (lat: 28.05, lon: -82.45));
    expect(again.recentSites, [
      'KTBW',
      'KJAX',
    ], reason: 'most recent first, no duplicates');
    expect(again.locationOptIn, LocationOptIn.yes);
    expect(again.dismissedSuggestion, (
      icao: 'KMLB',
      at: (lat: 28.0, lon: -82.0),
    ));

    await again.setChosenBy(SiteChosenBy.manual);
    final third = AppPrefs(store);
    await third.load();
    expect(
      (third.siteChosenBy, third.siteChosenAt),
      (SiteChosenBy.manual, null),
    );
  });

  test('recent sites keep five', () async {
    final prefs = AppPrefs(MemoryStore());
    for (final s in ['KAAA', 'KBBB', 'KCCC', 'KDDD', 'KEEE', 'KFFF']) {
      await prefs.setShown(site: s, product: 'N0Q');
    }
    expect(prefs.recentSites, ['KFFF', 'KEEE', 'KDDD', 'KCCC', 'KBBB']);
  });

  test('missing or corrupt values read as defaults', () async {
    final empty = AppPrefs(MemoryStore());
    await empty.load();
    expect(empty.site, isNull);
    expect(empty.product, isNull);
    expect(empty.siteChosenBy, SiteChosenBy.manual);
    expect(empty.siteChosenAt, isNull);
    expect(empty.recentSites, isEmpty);
    expect(empty.locationOptIn, LocationOptIn.unset);
    expect(empty.dismissedSuggestion, isNull);

    final corrupt = AppPrefs(
      MemoryStore({
        'v1.site': 'not a site',
        'v1.product': '<script>',
        'v1.siteChosenBy': 'telepathy',
        'v1.siteChosenAt': '95,10',
        'v1.recentSites': 'KTBW,,x,KJAX',
        'v1.locationOptIn': 'maybe',
        'v1.dismissedSuggestion': 'KMLB|nope',
      }),
    );
    await corrupt.load();
    expect((corrupt.site, corrupt.product), (null, null));
    expect(corrupt.siteChosenBy, SiteChosenBy.manual);
    expect(corrupt.siteChosenAt, isNull);
    expect(corrupt.recentSites, ['KTBW', 'KJAX'], reason: 'the good entries');
    expect(corrupt.locationOptIn, LocationOptIn.unset);
    expect(corrupt.dismissedSuggestion, isNull);
  });

  test('unavailable storage: defaults, and writes do not throw', () async {
    final prefs = AppPrefs(BrokenStore());
    await prefs.load();
    expect(prefs.site, isNull);
    await prefs.setShown(site: 'KTBW', product: 'N0Q');
    expect(prefs.site, 'KTBW', reason: 'held for this run');
  });
}
