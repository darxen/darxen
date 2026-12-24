import 'dart:async';

import 'package:flutter/foundation.dart';

import '../widgets/radar_source_controller.dart';
import '../widgets/radar_view.dart' show SiteMapRequest, SiteMapResource;
import '../widgets/radar_viewport.dart'
    show standardCities, standardMapOverlays;
import '../widgets/site_layer.dart' show standardSites;
import 'app_location.dart';
import 'app_prefs.dart';
import 'clock.dart';
import 'hd_policy.dart';
import 'location_service.dart';
import 'rust/api/sites.dart' show liveUriForSite;
import 'site_directory.dart';

/// What the app shows at launch.
enum StartupPhase {
  /// Reading the remembered choices.
  loading,

  /// The national map, with the welcome card until a radar opens.
  national,

  /// A radar (remembered, or the `RADAR_FILE` override).
  radar,
}

/// What [StartupController.locateMe] (or `useMyLocation`) did.
enum LocateResult {
  /// Centred the location already shown.
  recentred,

  /// Got a fix (and centred it, or opened the radar nearest it).
  located,

  /// Already asking or locating.
  busy,

  /// The user said no to the prompt (they can be asked again).
  denied,

  /// Refused for good: only the system settings can change it.
  blocked,

  /// The device's location services are off.
  servicesOff,

  /// Permitted (or unsupported), but no fix came.
  noFix,
}

/// A nearer radar the user may switch to: `You're near KJAX (35 km)`.
typedef SiteSuggestion = ({String icao, double km});

/// The last automatic switch, for its Undo: `Switched to KJAX`.
typedef AutoSwitch = ({String to, String from});

/// Decides what the app shows and keeps the chosen radar in step with the
/// user's location and the remembered choices ([AppPrefs]):
///
/// 1. With a [sourceOverride] (`RADAR_FILE`), shows exactly that; nothing else
///    runs.
/// 2. With a remembered site, opens it at once with its product. Only if
///    the user opted in and permission is already granted (never prompting
///    here) does a background fix run, applying the moved rule. With
///    [askEachLoad] (the web), an opted-in user whose permission was only
///    granted for a page load (Firefox unless "Remember", Chrome's "Allow
///    this time") is asked again, once per load, until they make it
///    permanent or refuse.
/// 3. Otherwise ([StartupPhase.national]) the national map and welcome card:
///    [useMyLocation] (the only place the OS prompt appears), the chooser,
///    or a click on the map.
///
/// **Moved rule** (each fix): if the radar nearest the fix
/// ([SiteDirectory.nearestPreferring]) is more than [movedKm] closer than
/// the one shown, a site the user's location chose switches to it ([autoSwitched],
/// with Undo); a site the user chose is only suggested ([suggestion]), and a
/// dismissed suggestion stays quiet until the user has moved [dismissMovedKm].
///
/// Every site or product shown is remembered, with who chose it.
///
/// **Links** ([start]'s opening location, [openLocation]): an address naming
/// a radar other than the remembered one is only a visit. It isn't
/// remembered, and the moved rule leaves it alone, until the user picks a
/// radar themselves.
class StartupController extends ChangeNotifier {
  StartupController({
    required this.prefs,
    required this.location,
    required this.directory,
    this.sourceOverride,
    this.open,
    this.uriForSite,
    this.catalog,
    this.refreshEvery = const Duration(minutes: 15),
    this.resumeAfter = const Duration(minutes: 15),
    this.movedKm = 50,
    this.dismissMovedKm = 100,
    this.askEachLoad = kIsWeb,
    this.hdPolicy = HdPolicy.none,
  });

  final AppPrefs prefs;
  final LocationService location;
  final SiteDirectory directory;

  /// `RADAR_FILE`: a source shown as is, skipping everything else.
  final String? sourceOverride;
  final LiveControllerFactory? open;
  final SiteUriBuilder? uriForSite;
  final ProductCatalog? catalog;

  /// How often the location is refreshed while the app is open.
  final Duration refreshEvery;

  /// Coming back to the foreground refreshes a fix older than this.
  final Duration resumeAfter;
  final double movedKm;
  final double dismissMovedKm;

  /// Whether an opted-in user without a lasting grant is asked again at
  /// launch. Browsers grant location per page load unless told to remember
  /// it, and their permission query then answers "prompt" ([LocationStatus.denied])
  /// although the user said yes before.
  final bool askEachLoad;

  /// Where HD is offered and whether it starts on; the saved choice
  /// (`v1.hd`) overrides the default.
  final HdPolicy hdPolicy;

  /// The default product for a remembered site without one.
  static const defaultProduct = 'N0Q';

  RadarSourceController? _sources;
  StartupPhase _phase = StartupPhase.loading;
  LocationStatus _status = LocationStatus.unsupported;
  bool _locating = false;
  String? _welcomeMessage;
  SiteSuggestion? _suggestion;
  AutoSwitch? _autoSwitched;
  Timer? _refresh;
  DateTime? _lastFixAt;
  bool _disposed = false;

  /// Granted for this load only ([askEachLoad]): the permission query still
  /// answers "prompt", but fixes come without asking.
  bool _grantedThisLoad = false;

  /// The location message sent the user to Settings ([openSettings]).
  bool _inSettings = false;

  /// Who chose the next site to be shown, and where the user was.
  SiteChosenBy? _nextChosenBy;
  LatLon? _nextChosenAt;
  String? _shownUri;

  /// The radar a link opened, while it isn't the remembered one.
  String? _visiting;
  String? _linkProblem;
  bool _switchingByItself = false;

  late final ProductCatalog _catalog = catalog ?? FfiProductCatalog();

  /// The user's location, for the map's dot; `null` without a fix.
  final fix = ValueNotifier<({double lat, double lon, double accuracyM})?>(
    null,
  );

  /// Bumped to centre the map on the location (`G`).
  final recenterRequests = ValueNotifier<int>(0);

  /// The radar sources, once [start] has decided what to show.
  RadarSourceController? get sources => _sources;
  StartupPhase get phase => _phase;

  /// Whether location can be offered at all.
  bool get locationAvailable => _status != LocationStatus.unsupported;

  /// A fix is being sought for "Use my location".
  bool get locating => _locating;

  /// Why "Use my location" did not work: `Couldn't get your location`.
  String? get welcomeMessage => _welcomeMessage;

  /// A radar is being switched to (or back from) by the moved rule, not
  /// picked by the user: true while the sources say so.
  bool get switchingByItself => _switchingByItself;

  /// What was wrong with a link, once: `There's no radar called KXYZ`.
  String? takeLinkProblem() {
    final problem = _linkProblem;
    _linkProblem = null;
    return problem;
  }

  /// The welcome card shows on the national map until a radar opens (or one
  /// is being switched to).
  bool get showWelcome =>
      _phase == StartupPhase.national &&
      (_sources?.isEmpty ?? true) &&
      _sources?.switchingTo == null;
  SiteSuggestion? get suggestion => _suggestion;
  AutoSwitch? get autoSwitched => _autoSwitched;

  /// Starts on a radar's map while its first frame is still to be found and
  /// decoded.
  void _prefetchMap(String icao) {
    final site = directory.byIcao(icao);
    if (site == null) return;
    SiteMapResource.prefetch(
      SiteMapRequest(
        site.latDeg,
        site.lonDeg,
        overlays: standardMapOverlays,
        cities: standardCities,
        sites: standardSites,
      ),
    );
  }

  RadarSourceController _makeSources(String initial) {
    final sources = RadarSourceController(
      initial,
      open: open,
      uriForSite: uriForSite,
      catalog: _catalog,
      hd: hdPolicy.isOn(prefs.hd),
      smooth: prefs.smooth,
      onSiteOpening: _prefetchMap,
    );
    sources.addListener(_onSources);
    return sources;
  }

  /// The product to show at [site] for an address asking for [product], or
  /// for none: the remembered one. The site's default where it doesn't
  /// offer that. Always the standard name, so an HD one leaves the HD
  /// switch alone.
  String _linkedProduct(String site, String? product) {
    String? offered(String? name) {
      if (name == null) return null;
      final p = _catalog.productOf('live://$site/$name');
      if (p == null) return null;
      final tilt = _catalog
          .availableProducts(site)
          .where((c) => c.family == p.family)
          .firstOrNull
          ?.tilts
          .where((t) => t.id == p.tiltId)
          .firstOrNull;
      if (tilt == null) return null;
      String named({bool hd = false}) =>
          _catalog.uriFor(site, p.family, p.tiltId, hd: hd).split('/').last;
      // Another network's name for it doesn't count (N0Q at a TDWR).
      final standard = named();
      return name == standard || (tilt.hdAvailable && name == named(hd: true))
          ? standard
          : null;
    }

    return offered(product ?? prefs.product) ??
        (uriForSite?.call(site, '') ??
                liveUriForSite(icao: site, currentProduct: ''))
            .split('/')
            .last;
  }

  /// Shows what an address asks for, after Back or Forward (or another
  /// address): its radar, or the national map.
  void openLocation(AppLocation location) {
    final sources = _sources;
    if (sources == null || (sourceOverride?.isNotEmpty ?? false)) return;
    _nextChosenBy = null;
    _nextChosenAt = null;
    _suggestion = null;
    _autoSwitched = null;
    final site = location.site;
    if (site == null || directory.byIcao(site) == null) {
      if (site != null) _linkProblem = _noRadar(site);
      _showNational();
      return;
    }
    _visiting = site == prefs.site ? null : site;
    sources.showProduct(site, _linkedProduct(site, location.product));
    notifyListeners();
  }

  static String _noRadar(String site) => "There's no radar called $site";

  /// Back to the national map and its welcome card, as before a radar was
  /// first picked. What is remembered stays.
  void _showNational() {
    final old = _sources;
    _visiting = null;
    if (old != null && old.isEmpty && old.switchingTo == null) {
      notifyListeners(); // already there
      return;
    }
    old?.removeListener(_onSources);
    _sources = _makeSources('');
    _phase = StartupPhase.national;
    _welcomeMessage = null;
    _shownUri = null;
    notifyListeners();
    old?.dispose();
  }

  /// Reads the remembered choices and decides what to show: the radar
  /// [opening] names, if it does.
  Future<void> start({AppLocation opening = AppLocation.national}) async {
    final override = sourceOverride;
    if (override != null && override.isNotEmpty) {
      _sources = RadarSourceController(
        override,
        open: open,
        uriForSite: uriForSite,
        catalog: catalog,
        onSiteOpening: _prefetchMap,
      );
      _phase = StartupPhase.radar;
      notifyListeners();
      return;
    }
    await prefs.load();
    _status = await location.status();
    if (_disposed) return;
    final linked = opening.site;
    final unknown = linked != null && directory.byIcao(linked) == null;
    if (unknown) _linkProblem = _noRadar(linked);
    final site = linked ?? prefs.site;
    if (site != null && !unknown && directory.byIcao(site) != null) {
      if (site != prefs.site) _visiting = site;
      _sources = _makeSources(
        'live://$site/${linked != null ? _linkedProduct(site, opening.product) : prefs.product ?? defaultProduct}',
      );
      _phase = StartupPhase.radar;
      _onSources();
      notifyListeners();
      if (prefs.locationOptIn == LocationOptIn.yes)
        unawaited(_locateAtLaunch());
    } else {
      _sources = _makeSources('');
      _phase = StartupPhase.national;
      notifyListeners();
    }
  }

  /// While no radar is shown or opening (the national view), reads the
  /// remembered radar again: another engine sharing the preferences (the
  /// phone app, for the car display) may have chosen one since [start].
  /// Opens it and returns true if so.
  Future<bool> reloadRemembered() async {
    bool idle() =>
        !_disposed &&
        _phase == StartupPhase.national &&
        _sources?.active == null &&
        _sources?.switchingTo == null &&
        !_locating;
    if (!idle()) return false;
    await prefs.load();
    final status = await location.status();
    if (!idle()) return false;
    _status = status;
    final site = prefs.site;
    if (site == null || directory.byIcao(site) == null) return false;
    final national = _sources?..removeListener(_onSources);
    _sources = _makeSources('live://$site/${prefs.product ?? defaultProduct}');
    _phase = StartupPhase.radar;
    _onSources();
    notifyListeners();
    national?.dispose();
    if (prefs.locationOptIn == LocationOptIn.yes) unawaited(_locateAtLaunch());
    return true;
  }

  /// For an app without an HD switch of its own (the car display): reads
  /// the saved choice again, which the phone app may have changed, and
  /// follows it.
  Future<void> followSavedHd() async {
    if (!hdPolicy.available || hdPolicy.hasControl) return;
    final saved = await prefs.reloadHd();
    if (_disposed) return;
    _sources?.setHd(hdPolicy.isOn(saved));
  }

  /// For the car display, which has no Smooth switch: follows the phone
  /// app's saved choice.
  Future<void> followSavedSmooth() async {
    final saved = await prefs.reloadSmooth();
    if (_disposed) return;
    _sources?.setSmooth(saved);
  }

  /// Remembers what is shown whenever the active source changes.
  void _onSources() {
    final sources = _sources;
    // A radar other than the link's: the user picked one.
    final selected = sources?.selectedSite;
    if (selected != null && selected != _visiting) _visiting = null;
    // The HD switch, once the user has turned it (the default isn't
    // saved, so a later default can change it).
    if (sources != null &&
        hdPolicy.available &&
        hdPolicy.hasControl &&
        sources.hd != hdPolicy.isOn(prefs.hd))
      unawaited(prefs.setHd(sources.hd));
    // The car only follows the phone's choice; it never saves one.
    if (sources != null &&
        hdPolicy.hasControl &&
        sources.smooth != prefs.smooth)
      unawaited(prefs.setSmooth(sources.smooth));
    final uri = sources?.activeUri;
    final site = sources?.activeSite;
    if (sources == null ||
        sources.active == null ||
        uri == null ||
        site == null ||
        site == _visiting ||
        // Leaving a link's radar, which is on screen until the next is ready.
        selected != site ||
        uri == _shownUri)
      return;
    _shownUri = uri;
    final siteChanged = site != prefs.site;
    final by = _nextChosenBy ?? (siteChanged ? SiteChosenBy.manual : null);
    unawaited(
      prefs.setShown(
        site: site,
        product: sources.activeProduct,
        by: by,
        at: _nextChosenAt,
      ),
    );
    _nextChosenBy = null;
    _nextChosenAt = null;
    if (_suggestion?.icao == site) _suggestion = null;
    if (_phase == StartupPhase.national) notifyListeners(); // the card goes
  }

  /// Shows [icao], chosen [by] (the chooser and map: [SiteChosenBy.manual]).
  void chooseSite(String icao, {SiteChosenBy by = SiteChosenBy.manual}) {
    final sources = _sources;
    if (sources == null) return;
    icao = icao.toUpperCase();
    final visited = icao == _visiting;
    _visiting = null;
    final f = fix.value;
    final at = by == SiteChosenBy.location && f != null
        ? (lat: f.lat, lon: f.lon)
        : null;
    if (icao == sources.activeSite && sources.active != null) {
      if (visited) {
        // The link's radar, now the user's own choice.
        _nextChosenBy = by;
        _nextChosenAt = at;
        sources.selectSite(icao);
        return;
      }
      // Already shown: who chose it changes, nothing else.
      unawaited(prefs.setChosenBy(by, at: at));
      sources.selectSite(icao); // cancels a switch in flight
      return;
    }
    _nextChosenBy = by;
    _nextChosenAt = at;
    sources.selectSite(icao);
  }

  void _chooseByItself(String icao, SiteChosenBy by) {
    _switchingByItself = true;
    try {
      chooseSite(icao, by: by);
    } finally {
      _switchingByItself = false;
    }
  }

  /// "Use my location" on the welcome card: asks for permission (the OS
  /// prompt appears only here and in [locateMe]), then opens the radar
  /// nearest the fix.
  Future<LocateResult> useMyLocation() async {
    if (_locating) return LocateResult.busy;
    _locating = true;
    _welcomeMessage = null;
    notifyListeners();
    final (result, f) = await _optIn();
    if (_disposed) return result;
    if (f == null) {
      _fail();
      return result;
    }
    final site = directory.nearestPreferring(f.lat, f.lon);
    if (site == null) {
      _fail();
      return LocateResult.noFix;
    }
    _locating = false;
    chooseSite(site.icao, by: SiteChosenBy.location);
    notifyListeners();
    return LocateResult.located;
  }

  /// The map's "My location" button, and `G`: centres the location, getting
  /// it first if there is none. Without permission, asks for it (opting back
  /// in); a nearer radar is only suggested, never switched to. On the
  /// welcome card's map, does what "Use my location" does.
  Future<LocateResult> locateMe() async {
    if (fix.value != null) {
      recenterRequests.value++;
      return LocateResult.recentred;
    }
    if (showWelcome) return useMyLocation();
    if (_locating) return LocateResult.busy;
    _locating = true;
    notifyListeners();
    final (result, f) = await _optIn();
    if (_disposed) return result;
    _locating = false;
    if (f != null) {
      _applyMoved(f);
      recenterRequests.value++;
    }
    notifyListeners();
    return result;
  }

  /// Asks for permission and, once granted, opts in and gets a fix (the
  /// cached one first, for an instant dot). Refusing opts out.
  Future<(LocateResult, Fix?)> _optIn() async {
    final status = _status = await location.request();
    if (_disposed) return (LocateResult.noFix, null);
    switch (status) {
      case LocationStatus.granted:
        break;
      case LocationStatus.denied || LocationStatus.deniedForever:
        await prefs.setLocationOptIn(LocationOptIn.no);
        return (
          status == LocationStatus.denied
              ? LocateResult.denied
              : LocateResult.blocked,
          null,
        );
      case LocationStatus.servicesOff:
        return (LocateResult.servicesOff, null);
      case LocationStatus.unsupported:
        return (LocateResult.noFix, null);
    }
    if (askEachLoad) _grantedThisLoad = true;
    await prefs.setLocationOptIn(LocationOptIn.yes);
    _startRefresh();
    final last = await location.lastKnown();
    if (_disposed) return (LocateResult.noFix, null);
    if (last != null) _setFix(last);
    final current = await location.current();
    final f = current ?? last;
    if (_disposed || f == null) return (LocateResult.noFix, null);
    _setFix(f);
    return (LocateResult.located, f);
  }

  /// Centres the map on the location, if there is one (the car).
  void recenterOnLocation() {
    if (fix.value != null) recenterRequests.value++;
  }

  /// Whether the location is on: shown, or opted in and permitted (the
  /// button's icon).
  bool get locationOn =>
      fix.value != null ||
      (_status == LocationStatus.granted &&
          prefs.locationOptIn == LocationOptIn.yes);

  void _fail() {
    if (_disposed) return;
    _locating = false;
    _welcomeMessage = "Couldn't get your location";
    notifyListeners();
  }

  void _setFix(Fix f) {
    fix.value = (lat: f.lat, lon: f.lon, accuracyM: f.accuracyM);
    _lastFixAt = clock.now();
  }

  /// Opted in: a background fix if permission is granted, or (with
  /// [askEachLoad]) once it is granted again for this load. A lasting
  /// refusal opts out; one for this load only (or a failed fix, which the
  /// web request also reports as a refusal) asks again next load.
  Future<void> _locateAtLaunch() async {
    if (_status == LocationStatus.denied && askEachLoad) {
      final status = _status = await location.request();
      if (_disposed) return;
      if (status == LocationStatus.deniedForever) {
        if (await location.status() == LocationStatus.deniedForever) {
          await prefs.setLocationOptIn(LocationOptIn.no);
        }
        return;
      }
      _grantedThisLoad = status == LocationStatus.granted;
      notifyListeners();
    }
    if (_status != LocationStatus.granted) return;
    _startRefresh();
    await _locate();
  }

  /// A background fix: the cached one for an instant dot, then a fresh one,
  /// with the moved rule applied to the best available.
  Future<void> _locate() async {
    final last = await location.lastKnown();
    if (_disposed) return;
    if (last != null) _setFix(last);
    final current = await location.current();
    if (_disposed) return;
    final f = current ?? last;
    if (f == null) return;
    _setFix(f);
    _applyMoved(f);
  }

  /// A refresh: only while opted in and granted, never prompting.
  Future<void> refreshFix() async {
    if (prefs.locationOptIn != LocationOptIn.yes) return;
    var status = await location.status();
    if (status == LocationStatus.denied && _grantedThisLoad)
      status = LocationStatus.granted;
    _status = status;
    if (_disposed || status != LocationStatus.granted) return;
    final f = await location.current();
    if (_disposed || f == null) return;
    _setFix(f);
    _applyMoved(f);
  }

  /// The location message's Settings action: Darxen's own page ([app]) or
  /// the device's location settings. Coming back with location allowed turns
  /// it on, as a tap of "My location" would.
  Future<void> openSettings({required bool app}) {
    _inSettings = true;
    return app ? location.openAppSettings() : location.openLocationSettings();
  }

  /// The app came back to the foreground: from Settings ([openSettings]),
  /// locates if location is now allowed; otherwise refreshes a fix older
  /// than [resumeAfter].
  void onResumed() {
    if (_inSettings) {
      _inSettings = false;
      unawaited(_backFromSettings());
      return;
    }
    final last = _lastFixAt;
    if (last == null || clock.now().difference(last) > resumeAfter)
      unawaited(refreshFix());
  }

  Future<void> _backFromSettings() async {
    final status = await location.status();
    if (_disposed || status != LocationStatus.granted) return;
    await locateMe(); // granted: no prompt
  }

  void _startRefresh() {
    _refresh?.cancel();
    _refresh = Timer.periodic(refreshEvery, (_) => unawaited(refreshFix()));
  }

  void _applyMoved(Fix f) {
    final sources = _sources;
    final shown = sources?.activeSite;
    if (sources == null || shown == null || sources.switchingTo != null) return;
    if (_visiting != null) return; // someone's link
    final current = directory.byIcao(shown);
    final candidate = directory.nearestPreferring(f.lat, f.lon);
    if (current == null || candidate == null || candidate.icao == current.icao)
      return;
    final toCurrent = distanceKm(f.lat, f.lon, current.latDeg, current.lonDeg);
    final toCandidate = distanceKm(
      f.lat,
      f.lon,
      candidate.latDeg,
      candidate.lonDeg,
    );
    if (toCurrent - toCandidate <= movedKm) return;
    if (prefs.siteChosenBy == SiteChosenBy.location) {
      _autoSwitched = (to: candidate.icao, from: current.icao);
      _suggestion = null;
      _chooseByItself(candidate.icao, SiteChosenBy.location);
    } else {
      final dismissed = prefs.dismissedSuggestion;
      if (dismissed != null &&
          dismissed.icao == candidate.icao &&
          distanceKm(f.lat, f.lon, dismissed.at.lat, dismissed.at.lon) <=
              dismissMovedKm) {
        return;
      }
      _suggestion = (icao: candidate.icao, km: toCandidate);
    }
    notifyListeners();
  }

  /// Undoes [autoSwitched]: back to the previous site, now the user's own
  /// choice, so location stops overriding it.
  void undoAutoSwitch() {
    final switched = _autoSwitched;
    if (switched == null) return;
    _autoSwitched = null;
    // The switch left no history entry, so neither does undoing it.
    _chooseByItself(switched.from, SiteChosenBy.manual);
    notifyListeners();
  }

  /// Hides the auto-switch notice.
  void dismissAutoSwitch() {
    if (_autoSwitched == null) return;
    _autoSwitched = null;
    notifyListeners();
  }

  /// The banner's Switch: the suggested site, now chosen by location.
  void acceptSuggestion() {
    final s = _suggestion;
    if (s == null) return;
    _suggestion = null;
    chooseSite(s.icao, by: SiteChosenBy.location);
    notifyListeners();
  }

  /// The banner's Not now: quiet for this site until the user has moved
  /// [dismissMovedKm] from here.
  void dismissSuggestion() {
    final s = _suggestion;
    final f = fix.value;
    if (s == null) return;
    _suggestion = null;
    if (f != null)
      unawaited(
        prefs.setDismissedSuggestion((
          icao: s.icao,
          at: (lat: f.lat, lon: f.lon),
        )),
      );
    notifyListeners();
  }

  @override
  void dispose() {
    _disposed = true;
    _refresh?.cancel();
    _sources?.removeListener(_onSources);
    _sources?.dispose();
    fix.dispose();
    recenterRequests.dispose();
    super.dispose();
  }
}
