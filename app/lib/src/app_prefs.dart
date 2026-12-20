import 'package:shared_preferences/shared_preferences.dart';

/// String key/value storage: [SharedPreferencesStore] in the app, an
/// in-memory map in tests.
abstract interface class KeyValueStore {
  Future<String?> getString(String key);
  Future<void> setString(String key, String value);
  Future<void> remove(String key);
}

/// [KeyValueStore] over `SharedPreferencesAsync`.
class SharedPreferencesStore implements KeyValueStore {
  SharedPreferencesStore([SharedPreferencesAsync? prefs])
    : _prefs = prefs ?? SharedPreferencesAsync();

  final SharedPreferencesAsync _prefs;

  @override
  Future<String?> getString(String key) => _prefs.getString(key);

  @override
  Future<void> setString(String key, String value) =>
      _prefs.setString(key, value);

  @override
  Future<void> remove(String key) => _prefs.remove(key);
}

/// [KeyValueStore] in memory.
class MemoryStore implements KeyValueStore {
  MemoryStore([Map<String, String>? values]) : values = values ?? {};

  final Map<String, String> values;

  @override
  Future<String?> getString(String key) async => values[key];

  @override
  Future<void> setString(String key, String value) async => values[key] = value;

  @override
  Future<void> remove(String key) async => values.remove(key);
}

/// Who picked the remembered site.
enum SiteChosenBy {
  /// The nearest radar to the user's location: a later fix may move it.
  location,

  /// The user (map, chooser, toolbar): location only suggests.
  manual,
}

/// Whether the user agreed to use their location.
enum LocationOptIn { unset, yes, no }

/// A latitude/longitude pair, degrees.
typedef LatLon = ({double lat, double lon});

/// A dismissed "You're near …" suggestion: which site, and where the user
/// was when they dismissed it.
typedef DismissedSuggestion = ({String icao, LatLon at});

/// The app's remembered choices, read once by [load] and written through
/// on every change. Every key has a `v1.` prefix; anything missing,
/// unreadable or malformed reads as the default, never an error.
class AppPrefs {
  AppPrefs(this.store);

  final KeyValueStore store;

  static const maxRecentSites = 5;

  static const _site = 'v1.site';
  static const _product = 'v1.product';
  static const _siteChosenBy = 'v1.siteChosenBy';
  static const _siteChosenAt = 'v1.siteChosenAt';
  static const _recentSites = 'v1.recentSites';
  static const _locationOptIn = 'v1.locationOptIn';
  static const _dismissedSuggestion = 'v1.dismissedSuggestion';
  static const _desktopUpdates = 'v1.desktopUpdates';
  static const _updateNoticeShown = 'v1.updateNoticeShown';
  static const _hd = 'v1.hd';
  static const _smooth = 'v1.smooth';
  static const _storm3dMode = 'v1.storm3dMode';
  static const _storm3dHeight = 'v1.storm3dHeight';

  String? _siteValue;
  String? _productValue;
  SiteChosenBy _chosenBy = SiteChosenBy.manual;
  LatLon? _chosenAt;
  List<String> _recent = const [];
  LocationOptIn _optIn = LocationOptIn.unset;
  DismissedSuggestion? _dismissed;
  bool _updates = true;
  String? _noticeShown;
  bool? _hdValue;
  bool _smoothValue = false;
  String? _storm3dModeValue;
  double? _storm3dHeightValue;

  /// The last site shown (ICAO, upper case).
  String? get site => _siteValue;

  /// The last product shown, as in its `live://` URI: `N0Q`.
  String? get product => _productValue;
  SiteChosenBy get siteChosenBy => _chosenBy;

  /// Where the user was when their location picked [site].
  LatLon? get siteChosenAt => _chosenAt;

  /// Most recent first, at most [maxRecentSites].
  List<String> get recentSites => _recent;
  LocationOptIn get locationOptIn => _optIn;
  DismissedSuggestion? get dismissedSuggestion => _dismissed;

  /// The desktop app checks for updates by itself (on unless turned off).
  bool get desktopUpdates => _updates;

  /// The last version whose "update ready" notice was shown.
  String? get updateNoticeShown => _noticeShown;

  /// The HD switch as last set: `null` until the user sets it (then the
  /// platform's default holds, `HdPolicy.defaultOn`).
  bool? get hd => _hdValue;

  /// The Smooth switch: off until turned on, on every platform, so the
  /// bins show as the radar measured them.
  bool get smooth => _smoothValue;

  /// Reads every key.
  Future<void> load() async {
    Future<String?> read(String key) async {
      try {
        return await store.getString(key);
      } catch (_) {
        return null; // storage unavailable: defaults
      }
    }

    final site = (await read(_site))?.trim().toUpperCase();
    _siteValue = site != null && _isIcao(site) ? site : null;
    final product = (await read(_product))?.trim().toUpperCase();
    _productValue =
        product != null && RegExp(r'^[A-Z0-9]{2,6}$').hasMatch(product)
        ? product
        : null;
    _chosenBy =
        SiteChosenBy.values.asNameMap()[await read(_siteChosenBy)] ??
        SiteChosenBy.manual;
    _chosenAt = _parseLatLon(await read(_siteChosenAt));
    _recent = [
      for (final s in (await read(_recentSites) ?? '').split(','))
        if (_isIcao(s.trim().toUpperCase())) s.trim().toUpperCase(),
    ].take(maxRecentSites).toList();
    _optIn =
        LocationOptIn.values.asNameMap()[await read(_locationOptIn)] ??
        LocationOptIn.unset;
    final dismissed = (await read(_dismissedSuggestion))?.split('|');
    final at = dismissed != null && dismissed.length == 2
        ? _parseLatLon(dismissed[1])
        : null;
    _dismissed = at != null && _isIcao(dismissed![0])
        ? (icao: dismissed[0], at: at)
        : null;
    _updates = await read(_desktopUpdates) != 'false';
    _noticeShown = await read(_updateNoticeShown);
    _hdValue = switch (await read(_hd)) {
      'true' => true,
      'false' => false,
      _ => null,
    };
    _smoothValue = await read(_smooth) == 'true';
    _storm3dModeValue = await read(_storm3dMode);
    _storm3dHeightValue = double.tryParse(await read(_storm3dHeight) ?? '');
  }

  static bool _isIcao(String s) => RegExp(r'^[A-Z]{4}$').hasMatch(s);

  static LatLon? _parseLatLon(String? s) {
    final parts = s?.split(',');
    if (parts == null || parts.length != 2) return null;
    final lat = double.tryParse(parts[0]);
    final lon = double.tryParse(parts[1]);
    if (lat == null || lon == null || lat.abs() > 90 || lon.abs() > 180)
      return null;
    return (lat: lat, lon: lon);
  }

  static String _formatLatLon(LatLon p) =>
      '${p.lat.toStringAsFixed(4)},${p.lon.toStringAsFixed(4)}';

  Future<void> _write(String key, String? value) async {
    try {
      if (value == null) {
        await store.remove(key);
      } else {
        await store.setString(key, value);
      }
    } catch (_) {
      // Storage unavailable: the choice holds for this run.
    }
  }

  /// Remembers [site] showing [product], chosen [by], and moves it to the
  /// front of [recentSites]. [at] is where the user was for a location
  /// choice.
  Future<void> setShown({
    required String site,
    required String product,
    SiteChosenBy? by,
    LatLon? at,
  }) async {
    site = site.toUpperCase();
    _siteValue = site;
    _productValue = product.toUpperCase();
    final writes = [_write(_site, site), _write(_product, _productValue)];
    if (by != null) {
      _chosenBy = by;
      _chosenAt = by == SiteChosenBy.location ? at : null;
      writes
        ..add(_write(_siteChosenBy, by.name))
        ..add(
          _write(
            _siteChosenAt,
            _chosenAt == null ? null : _formatLatLon(_chosenAt!),
          ),
        );
    }
    _recent = [
      site,
      ..._recent.where((s) => s != site),
    ].take(maxRecentSites).toList();
    writes.add(_write(_recentSites, _recent.join(',')));
    await Future.wait(writes);
  }

  /// Marks the remembered site as the user's own choice.
  Future<void> setChosenBy(SiteChosenBy by, {LatLon? at}) async {
    _chosenBy = by;
    _chosenAt = by == SiteChosenBy.location ? at : null;
    await Future.wait([
      _write(_siteChosenBy, by.name),
      _write(
        _siteChosenAt,
        _chosenAt == null ? null : _formatLatLon(_chosenAt!),
      ),
    ]);
  }

  Future<void> setLocationOptIn(LocationOptIn value) async {
    _optIn = value;
    await _write(_locationOptIn, value.name);
  }

  Future<void> setDismissedSuggestion(DismissedSuggestion? value) async {
    _dismissed = value;
    await _write(
      _dismissedSuggestion,
      value == null ? null : '${value.icao}|${_formatLatLon(value.at)}',
    );
  }

  Future<void> setDesktopUpdates(bool on) async {
    _updates = on;
    await _write(_desktopUpdates, on ? 'true' : 'false');
  }

  Future<void> setUpdateNoticeShown(String version) async {
    _noticeShown = version;
    await _write(_updateNoticeShown, version);
  }

  /// Reads the HD switch again: another engine sharing the preferences
  /// (the phone app, for the car display) may have set it.
  Future<bool?> reloadHd() async {
    String? value;
    try {
      value = await store.getString(_hd);
    } catch (_) {
      return _hdValue;
    }
    return _hdValue = switch (value) {
      'true' => true,
      'false' => false,
      _ => null,
    };
  }

  /// Reads [smooth] again (another engine sharing the preferences, the
  /// phone app, may have changed it).
  Future<bool> reloadSmooth() async {
    try {
      _smoothValue = await store.getString(_smooth) == 'true';
    } catch (_) {}
    return _smoothValue;
  }

  Future<void> setSmooth(bool on) async {
    _smoothValue = on;
    await _write(_smooth, on ? 'true' : 'false');
  }

  Future<void> setHd(bool on) async {
    _hdValue = on;
    await _write(_hd, on ? 'true' : 'false');
  }

  /// What the 3D view shows (a `Storm3DMode` name), once chosen.
  String? get storm3dMode => _storm3dModeValue;

  Future<void> setStorm3dMode(String mode) async {
    _storm3dModeValue = mode;
    await _write(_storm3dMode, mode);
  }

  /// How many times their true height the 3D view draws storms, once set.
  double? get storm3dHeight => _storm3dHeightValue;

  Future<void> setStorm3dHeight(double times) async {
    _storm3dHeightValue = times;
    await _write(_storm3dHeight, '$times');
  }
}
