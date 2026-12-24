import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/widgets.dart';

import '../src/clock.dart';
import '../src/perf.dart';
import '../src/rust/api/live.dart';

import '../src/rust/api/annotation.dart';
import '../src/rust/api/products.dart';
import '../src/rust/api/sites.dart';
import '../src/site_status.dart';
import 'frame_errors.dart';
import 'live_radar.dart';
import 'radar_info_overlay.dart';
import 'site_layer.dart';
import 'site_notice.dart';

/// Opens a live source: `LiveRadarController.live` in the app, a fake in
/// tests.
typedef LiveControllerFactory = LiveRadarController Function(
  String uri,
  int frameCount,
);

/// The `live://` URI for site `icao` with the product closest to
/// `currentProduct` on that site's network (`liveUriForSite`).
typedef SiteUriBuilder = String Function(String icao, String currentProduct);

/// Whether [source] is a `live://` URI.
bool isLiveUri(String source) => source.toLowerCase().startsWith('live://');

/// The products sites offer and their URIs: the Rust catalogue in the app
/// ([FfiProductCatalog]), a fake in tests.
abstract interface class ProductCatalog {
  /// Every family, in toolbar and key order.
  List<FamilyInfo> families();

  /// What site [icao] offers, lowest tilt first; empty for an unknown site.
  List<ProductChoiceInfo> availableProducts(String icao);

  /// The `live://` URI for [family] at [tiltId] on [icao], or with [hd] its
  /// super-resolution twin. Throws when the site does not offer it.
  String uriFor(String icao, Family family, String tiltId, {bool hd = false});

  /// The site, family, tilt and resolution [uri] shows, if it is a
  /// catalogue product.
  ProductRef? productOf(String uri);
}

/// [ProductCatalog] over `api/products.rs`.
class FfiProductCatalog implements ProductCatalog {
  FfiProductCatalog();

  /// Products by URI. The app asks on every step of a loop, and only ever
  /// sees a few hundred.
  final Map<String, ProductRef?> _products = {};

  @override
  List<FamilyInfo> families() => productFamilies();

  @override
  List<ProductChoiceInfo> availableProducts(String icao) {
    try {
      return Perf.syncSpan(
        'catalog',
        'available_products',
        () => availableProductsFor(icao),
        {'site': icao},
      );
    } catch (_) {
      return const [];
    }
  }

  @override
  String uriFor(String icao, Family family, String tiltId, {bool hd = false}) =>
      liveUriFor(icao: icao, family: family, tiltId: tiltId, hd: hd);

  @override
  ProductRef? productOf(String uri) =>
      _products.putIfAbsent(uri, () => productOfUri(uri: uri));
}

/// `availableProducts` from the bridge (named apart from the interface's).
List<ProductChoiceInfo> availableProductsFor(String icao) =>
    availableProducts(icao: icao);

/// TDWR's long-range scan.
bool isLongRange(TiltInfo tilt) => tilt.id == 'lr';

/// The ids of the whole-volume products' variants: composite range, layer,
/// precipitation period, or `v` (the one ET, VIL and precipitation rate
/// product).
const _wholeVolumeTiltIds = {
  '124',
  '248',
  'll',
  'lm',
  'lh',
  'v',
  '1h',
  '3h',
  '24h',
  'st',
};

/// How much older than the site's newest scan a product's newest may be
/// before it is stale: [RadarSourceController.staleAfterSeconds] for the
/// products that update every volume, 75 min for the hourly 3-hour
/// precipitation, and 25 h for the daily 24-hour one, whose newest frame
/// is up to a day old by design.
int staleAllowanceSeconds(UpdatePeriod update) => switch (update) {
  UpdatePeriod.volume => RadarSourceController.staleAfterSeconds,
  UpdatePeriod.hourly => 75 * 60,
  UpdatePeriod.daily => 25 * 60 * 60,
};

/// A whole-volume product's variant (`124 nmi`, `Low 0–24 kft`, `24
/// hours`), not an elevation.
bool isWholeVolume(TiltInfo tilt) => _wholeVolumeTiltIds.contains(tilt.id);

/// Whether [tiltId] names a whole-volume grid's variant.
bool isWholeVolumeId(String tiltId) => _wholeVolumeTiltIds.contains(tiltId);

/// A tilt's label: the real angle once a frame has shown it (`0.5°`,
/// `−0.2°`), the nominal one with `~` before (`~0.9°`), `below 0.5°` for a
/// tilt below 0.5° not seen yet, `long range`, or a grid's variant
/// (`124 nmi`, `Mid 24–33 kft`; empty for ET and VIL, which have one).
String tiltLabel(TiltInfo tilt, double? realDeg) {
  if (isLongRange(tilt)) return 'long range';
  if (isWholeVolume(tilt)) return tilt.label ?? '';
  if (realDeg != null) return angleLabel(realDeg);
  final nominal = tilt.nominalDeg;
  return nominal == null ? 'below 0.5°' : '~${nominal.toStringAsFixed(1)}°';
}

/// `0.5°`, `−0.2°` (a real minus sign).
String angleLabel(double deg) =>
    '${deg.toStringAsFixed(1).replaceFirst('-', '\u2212')}°';

/// A tilt below 0.5°, which only a few sites have.
bool isSubHalfDegree(TiltInfo tilt) =>
    tilt.nominalDeg == null && !isLongRange(tilt) && !isWholeVolume(tilt);

/// The scan cadence of [frames] (oldest first), in seconds: the median gap
/// between the newest [window] scans, clamped to 1–12 min; 5 min with fewer
/// than two. The same rule as the Rust `PollSchedule::cadence`.
int scanCadenceSeconds(List<LiveFrameInfo> frames, {int window = 6}) {
  final recent = frames.sublist(
    (frames.length - window).clamp(0, frames.length),
  );
  final gaps = [
    for (var i = 1; i < recent.length; i++)
      (recent[i].scanTimeEpoch - recent[i - 1].scanTimeEpoch).toInt(),
  ].where((g) => g > 0).toList()..sort();
  if (gaps.isEmpty) return 5 * 60;
  final mid = gaps.length ~/ 2;
  final median = gaps.length.isOdd
      ? gaps[mid]
      : (gaps[mid - 1] + gaps[mid]) ~/ 2;
  return median.clamp(60, 12 * 60);
}

/// Holds back a newly opened source's cached frames while they are much
/// older than what was on screen, until its first listing (or a timeout).
class _FreshGate {
  _FreshGate({
    required this.refEpoch,
    required this.cadence,
    this.slack = 0,
    required this.started,
    required this.onTimeout,
  });

  /// Scans at least this new are fresh (see [RadarSourceController.freshScans]),
  /// or within [slack] for a product that updates hourly or daily.
  int get freshFrom =>
      refEpoch - math.max(RadarSourceController.freshScans * cadence, slack);

  final int refEpoch;
  final int cadence;

  /// How old the source's own product may be: 0 for one that updates every
  /// volume, else its [staleAllowanceSeconds].
  final int slack;

  /// When the source was opened.
  final DateTime started;
  int get startEpoch => started.millisecondsSinceEpoch ~/ 1000;

  /// Re-checks the gate once [RadarSourceController.pendingFreshTimeout]
  /// has passed; armed only while holding a source back.
  final VoidCallback onTimeout;
  Timer? _timer;

  bool get timedOut => !clock.now().isBefore(
    started.add(RadarSourceController.pendingFreshTimeout),
  );

  void arm() {
    if (_timer != null) return;
    final remaining = started
        .add(RadarSourceController.pendingFreshTimeout)
        .difference(clock.now());
    _timer = Timer(remaining.isNegative ? Duration.zero : remaining, onTimeout);
  }

  void cancel() => _timer?.cancel();
}

/// What the app shows, which radar site and which product.
///
/// Holds the [active] live controller (or, until a site is picked, the
/// initial [filePath]) and, during a switch, the [pending] one:
///
/// 1. [selectSite] opens the new site's source with the product closest to
///    the current one; [selectProduct], [selectTilt], [stepTilt] and
///    [previousProduct] open another product at the same site. Either keeps
///    the frame count.
/// 2. The old source stays on screen while the new one has no frames;
///    [statusText] says what is loading meanwhile, or why it failed.
/// 3. Once the new source lists frames it becomes [active]. After a site
///    switch the old one is disposed (stopping its watch). After a product
///    switch it stays [warm] for [warmFor]: switching back to it in that
///    time is instant and keeps its loop position. Choosing a third product
///    disposes it.
///
/// Selecting what is already shown cancels a switch in flight; selecting
/// what is already being switched to does nothing.
///
/// **HD** ([hd], [setHd]): one switch for every family. Each product opened
/// is the chosen family and tilt, in super resolution when the switch is on
/// and the tilt has it ([TiltInfo.hdAvailable]), else the standard product
/// ([hdUnavailableReason] says why). If an HD source can't be reached on
/// two polls in a row, or has no files after its first listing, the
/// standard product is shown instead ([hdFellBack]), with the switch left
/// on; HD is tried again on the next product or site switch, or after
/// [hdRetryAfter].
///
/// **Smooth** ([smooth], [setSmooth]): draw each pixel from the value
/// interpolated between the four nearest bins. One switch for every
/// family; HCA's classes can't be blended, so they draw as measured
/// ([smoothUnavailableReason]). It changes only how frames are drawn, never
/// which product is open.
///
/// A new source's first update comes from the disk cache, before any
/// listing, and may be days old. Its frames are shown only when fresh:
/// within [freshScans] scans of the active product's newest (of now, with
/// nothing on screen: a cold launch). Until then the radar is cleared
/// ([radarCleared]: the map stays, the sweep goes) and the switch waits for
/// the source's first listing, an error or offline update, or
/// [pendingFreshTimeout], then shows whatever it has.
class RadarSourceController extends ChangeNotifier implements SitePicker {
  RadarSourceController(
    String initial, {
    LiveControllerFactory? open,
    SiteUriBuilder? uriForSite,
    ProductCatalog? catalog,
    this.defaultFrameCount = 12,
    this.warmFor = const Duration(minutes: 5),
    bool hd = false,
    bool smooth = false,
    this.hdRetryAfter = const Duration(minutes: 15),
    this.onSiteOpening,
  }) : _hd = hd,
       _smooth = smooth,
       _open =
           open ?? ((uri, n) => LiveRadarController.live(uri, frameCount: n)),
       _uriForSite =
           uriForSite ??
           ((icao, p) => liveUriForSite(icao: icao, currentProduct: p)),
       catalog = catalog ?? FfiProductCatalog(),
       filePath = isLiveUri(initial) || initial.isEmpty ? null : initial {
    if (isLiveUri(initial)) {
      final uri = _withHd(initial);
      _activeUri = uri;
      final site = _siteOf(uri);
      if (site != null) onSiteOpening?.call(site);
      try {
        _setActive(_openWatch(uri, defaultFrameCount));
        _activeGate = _startGate(uri, () {
          if (_checkActiveGate()) notifyListeners();
        });
        _checkActiveGate();
      } catch (error) {
        _error = error;
      }
    }
  }

  final LiveControllerFactory _open;

  /// Called with a site's id when its watch is about to open and another
  /// site (or none) is shown: its map can load while its frames do.
  final void Function(String icao)? onSiteOpening;

  bool _foreground = true;

  /// Opens a watch, paused while the app is out of sight.
  LiveRadarController _openWatch(String uri, int frameCount) =>
      _open(uri, frameCount)..setPaused(!_foreground);

  /// Whether the app is in sight. Out of sight, the watches stop polling;
  /// back in view, they poll for the scans missed. See
  /// [LiveRadarController.setPaused].
  void setForeground(bool foreground) {
    if (foreground == _foreground) return;
    _foreground = foreground;
    for (final watch in {_active, _pending, _warm}.nonNulls) {
      watch.setPaused(!foreground);
    }
  }

  final SiteUriBuilder _uriForSite;
  final ProductCatalog catalog;

  /// Frames a new live source keeps when there is no active one to copy.
  final int defaultFrameCount;

  /// How long the previous product keeps watching after a product switch.
  final Duration warmFor;

  /// How long after falling back from HD it is tried again.
  final Duration hdRetryAfter;

  bool _hd;
  bool _smooth;

  /// HD failed and the standard product is shown (see the class note).
  bool _hdFellBack = false;
  Timer? _hdRetry;

  /// HD polls failed in a row, and the last update counted.
  int _hdFailures = 0;
  Object? _hdSeen;

  /// A product whose newest scan is this much older than the site's newest
  /// (from any product watched) is marked stale: some tilts only update in
  /// some VCPs.
  static const staleAfterSeconds = 20 * 60;

  /// A new source's newest scan is fresh within this many scans of the
  /// newest one on screen.
  static const freshScans = 3;

  /// How long a stale cached source is held back waiting for its listing.
  static const pendingFreshTimeout = Duration(seconds: 10);

  /// A listing this recent before the source opened counts as its own (the
  /// monitor skips listing a product checked within the last minute).
  static const recentListingSeconds = 90;

  /// The initial file, directory or `mock://` source, shown until a site is
  /// selected; `null` for a `live://` start, or for none (an empty initial
  /// source: the national map, until a site is selected).
  final String? filePath;

  /// Nothing is shown yet: no source was given and none has been selected.
  bool get isEmpty => _active == null && filePath == null && _activeUri == null;

  LiveRadarController? _active;
  String? _activeUri;
  Object? _error;

  LiveRadarController? _pending;
  String? _pendingUri;
  String? _pendingSite;
  bool _pendingIsProduct = false;
  Object? _switchError;

  _FreshGate? _pendingGate;
  bool _pendingHeld = false;

  /// The initial source's gate (a cold launch), until it passes.
  _FreshGate? _activeGate;
  bool _activeHeld = false;

  LiveRadarController? _warm;
  String? _warmUri;
  Timer? _warmTimer;

  /// The product shown before the current one at this site, for
  /// [previousProduct].
  String? _previousUri;

  /// The last elevation shown (not a grid's variant), which switching back
  /// from a grid to a tilted family restores.
  String? _lastRadialTiltId;

  bool _sitesVisible = true;
  bool _disposed = false;

  /// Real elevations seen, by `SITE/family/tilt`.
  final _angles = <String, double>{};
  int? _vcp;

  /// Newest scan seen at each site, from any product.
  final _siteNewest = <String, int>{};

  /// `SITE/family/tilt` keys found stale.
  final _stale = <String>{};

  /// `SITE/family/tilt` keys whose directory the server had no files in
  /// ([LiveUpdate.noFrames]), and those that have shown frames.
  final _empty = <String>{};
  final _yielded = <String>{};

  late final List<FamilyInfo> _families = catalog.families();
  final _available = <String, List<ProductChoiceInfo>>{};

  /// Whether the radar layer is cleared: a new source's cached frames are
  /// too old to show until its first listing. The map, site pips and
  /// overlay text stay.
  bool get radarCleared => _pendingHeld || _activeHeld;

  /// The live source on screen; `null` while the initial file is shown (or
  /// the initial URI was invalid: see [error]).
  LiveRadarController? get active => _active;

  /// The URI [active] watches.
  String? get activeUri => _activeUri;

  /// Why the initial `live://` URI could not be opened.
  Object? get error => _error;

  /// The source being switched to, until it has frames.
  LiveRadarController? get pending => _pending;

  /// The previous product, still watched (see [warmFor]).
  LiveRadarController? get warm => _warm;

  /// The site being switched to, upper case, until its frames arrive
  /// (also during a product switch at the same site).
  String? get switchingTo => _pendingSite;

  /// Why the switch has nothing to show (e.g. the radar is down); the old
  /// picture stays meanwhile.
  Object? get switchError => _switchError;

  /// The active site, upper case: `KTBW`.
  String? get activeSite => _siteOf(_activeUri);

  /// The active product as given in its URI (`N0Q`), or empty for none.
  String get activeProduct {
    final uri = _activeUri;
    return uri == null ? '' : _productOf(uri);
  }

  static String _productOf(String uri) {
    final parts = liveSourceLabel(uri).split(' ');
    return parts.length > 1 ? parts[1] : '';
  }

  static String? _siteOf(String? uri) {
    if (uri == null) return null;
    final label = liveSourceLabel(uri);
    return label.isEmpty ? null : label.split(' ').first;
  }

  @override
  String? get selectedSite => _pendingSite ?? activeSite;

  @override
  bool get sitesVisible => _sitesVisible;

  @override
  void toggleSites() {
    _sitesVisible = !_sitesVisible;
    notifyListeners();
  }

  // -- Products ---------------------------------------------------------------

  /// Every family, in toolbar and key order.
  List<FamilyInfo> get families => _families;

  /// The display name of [family]: `Storm-relative velocity`.
  String familyName(Family family) => _families
      .firstWhere(
        (f) => f.family == family,
        orElse: () => _fallbackFamily(family),
      )
      .displayName;

  FamilyInfo _fallbackFamily(Family family) => FamilyInfo(
    family: family,
    displayName: family.name,
    short: family.name.toUpperCase(),
  );

  /// What [selectedSite] offers; empty while a file is shown.
  List<ProductChoiceInfo> get availableProducts {
    final site = selectedSite;
    if (site == null) return const [];
    return _productsAt(site);
  }

  /// The tilts [family] has at [selectedSite], lowest first. A tilt below
  /// 0.5° other than the lowest is left out once its directory turned out
  /// empty, unless it has shown frames this session (`y`/`z` exist at four
  /// sites but are rarely filled).
  List<TiltInfo> tiltsOf(Family family) {
    final tilts =
        availableProducts.where((p) => p.family == family).firstOrNull?.tilts ??
        const <TiltInfo>[];
    final site = selectedSite;
    if (site == null || _empty.isEmpty) return tilts;
    return [
      for (final (i, t) in tilts.indexed)
        if (i == 0 ||
            !isSubHalfDegree(t) ||
            !_isEmpty(_key(site, family, t.id)))
          t,
    ];
  }

  bool _isEmpty(String key) => _empty.contains(key) && !_yielded.contains(key);

  /// Records whether the source watching [uri] has shown frames or found its
  /// directory empty; true if what [tiltsOf] hides changed.
  bool _noteYield(String? uri, LiveRadarController? source) {
    final product = uri == null ? null : catalog.productOf(uri);
    if (product == null || source == null) return false;
    final key = _key(product.site, product.family, product.tiltId);
    final before = _isEmpty(key);
    if (source.frames.isNotEmpty) {
      _yielded.add(key);
    } else if (source.lastUpdate?.noFrames ?? false) {
      _empty.add(key);
    }
    return _isEmpty(key) != before;
  }

  List<ProductChoiceInfo> _productsAt(String site) =>
      _available[site] ??= catalog.availableProducts(site);

  /// Whether [p]'s tilt has a super-resolution twin.
  bool _hdAvailable(ProductRef p) =>
      _productsAt(p.site)
          .where((c) => c.family == p.family)
          .firstOrNull
          ?.tilts
          .where((t) => t.id == p.tiltId)
          .firstOrNull
          ?.hdAvailable ??
      false;

  // -- HD -------------------------------------------------------------------

  /// The HD switch: super resolution wherever the product has it.
  bool get hd => _hd;

  /// Whether the product shown or being switched to has HD.
  bool get selectedHasHd {
    final p = selectedProduct;
    return p != null && _hdAvailable(p);
  }

  /// Whether the product shown or being switched to is in HD.
  bool get selectedIsHd => selectedProduct?.hd ?? false;

  /// Why the HD switch can't apply here: `HD isn't available for Velocity
  /// 2.4°`, `HD isn't available for TDWR sites`; `null` where it can.
  String? get hdUnavailableReason {
    final p = selectedProduct;
    if (p == null || _hdAvailable(p)) return null;
    if (p.tdwr) return "HD isn't available for TDWR sites";
    return "HD isn't available for ${productLabel(p)}";
  }

  /// HD is on, but failed, so the standard product is shown.
  bool get hdFellBack => _hd && _hdFellBack;

  /// Turns HD on or off, switching the product shown to match. Back within
  /// [warmFor] is instant (the other resolution stays warm).
  void setHd(bool on) {
    Perf.instant('ui', 'set_hd', {'on': on});
    if (on == _hd) return;
    _hd = on;
    _resetHdFallback();
    _reresolve();
    notifyListeners();
  }

  void toggleHd() => setHd(!_hd);

  // -- Smooth ---------------------------------------------------------------

  /// The Smooth switch (see the class note).
  bool get smooth => _smooth;

  /// Why smoothing can't apply to the product shown or being switched to;
  /// `null` where it can.
  String? get smoothUnavailableReason =>
      selectedProduct?.family == Family.hydrometeorClass
      ? "Classes can't be blended"
      : null;

  void setSmooth(bool on) {
    Perf.instant('ui', 'set_smooth', {'on': on});
    if (on == _smooth) return;
    _smooth = on;
    notifyListeners();
  }

  void toggleSmooth() => setSmooth(!_smooth);

  void _resetHdFallback() {
    _hdFellBack = false;
    _hdRetry?.cancel();
    _hdRetry = null;
    _hdFailures = 0;
  }

  /// [uri] at the resolution the switch asks for: HD when on, available
  /// and not fallen back; standard otherwise.
  String _withHd(String uri) {
    final p = catalog.productOf(uri);
    if (p == null) return uri;
    final want = _hd && !_hdFellBack && _hdAvailable(p);
    if (p.hd == want) return uri;
    try {
      return catalog.uriFor(p.site, p.family, p.tiltId, hd: want);
    } catch (_) {
      return uri;
    }
  }

  /// Switches what is shown (or being switched to) to the resolution
  /// [_withHd] asks for.
  void _reresolve() {
    final uri = _pendingUri ?? _activeUri;
    final site = selectedSite;
    if (uri == null || site == null) return;
    final next = _withHd(uri);
    if (next != uri) _switchTo(next, site);
  }

  /// Counts [source]'s failed polls while it shows an HD [uri], and falls
  /// back after the second in a row (or an empty bucket after the first
  /// listing).
  void _checkHd(LiveRadarController? source, String? uri) {
    if (source == null || uri == null || !_hd || _hdFellBack) return;
    if (!(catalog.productOf(uri)?.hd ?? false)) return;
    final update = source.lastUpdate;
    final seen = source.streamError ?? update;
    if (seen == null || identical(seen, _hdSeen)) return;
    _hdSeen = seen;
    final empty = update?.noFrames ?? false;
    final failed =
        source.streamError != null ||
        update!.offline ||
        update.errorKind == LiveErrorKind.unreachable;
    _hdFailures = failed ? _hdFailures + 1 : 0;
    if (!empty && _hdFailures < 2) return;
    // Not from inside the source's own notification: the switch disposes
    // it.
    scheduleMicrotask(_fallBackFromHd);
  }

  void _fallBackFromHd() {
    if (_disposed || _hdFellBack || !_hd) return;
    _hdFellBack = true;
    _hdFailures = 0;
    _hdRetry = Timer(hdRetryAfter, () {
      if (_disposed) return;
      _resetHdFallback();
      _reresolve();
      notifyListeners();
    });
    _reresolve();
    notifyListeners();
  }

  /// Whether [selectedSite] offers [family].
  bool offers(Family family) => tiltsOf(family).isNotEmpty;

  /// The product being shown or switched to: what the toolbar marks.
  ProductRef? get selectedProduct {
    final uri = _pendingUri ?? _activeUri;
    return uri == null ? null : catalog.productOf(uri);
  }

  /// Whether [selectedSite] is a TDWR.
  bool get selectedIsTdwr => selectedProduct?.tdwr ?? false;

  /// [p]'s name in standard resolution, as addresses give it: `N0Q`, also
  /// for `N0B`. `null` where the site doesn't offer it.
  String? standardName(ProductRef p) {
    if (p == _named?.$1) return _named!.$2;
    String? name;
    try {
      name = _productOf(catalog.uriFor(p.site, p.family, p.tiltId));
    } catch (_) {
      // Not offered.
    }
    _named = (p, name);
    return name;
  }

  /// The last [standardName] asked for: it is, on every notification.
  (ProductRef, String?)? _named;

  String _key(String site, Family family, String tiltId) =>
      '$site/${family.name}/$tiltId';

  /// The real elevation of [tiltId] for [family] at [selectedSite], once a
  /// frame of it has been shown.
  double? realAngle(Family family, String tiltId) {
    final site = selectedSite;
    return site == null ? null : _angles[_key(site, family, tiltId)];
  }

  /// [tiltLabel] for [tilt] of [family] at the selected site.
  String labelOfTilt(Family family, TiltInfo tilt) =>
      tiltLabel(tilt, realAngle(family, tilt.id));

  /// Whether [tiltId] of [family] was found stale at the selected site.
  bool isStale(Family family, String tiltId) {
    final site = selectedSite;
    return site != null && _stale.contains(_key(site, family, tiltId));
  }

  /// `Velocity 0.5°`, `Reflectivity long range`, `Composite reflectivity
  /// 124 nmi`, `Echo tops`.
  String productLabel(ProductRef p) {
    final tilt = tiltsOf(p.family).where((t) => t.id == p.tiltId).firstOrNull;
    final angle = tilt == null ? p.tiltId : labelOfTilt(p.family, tilt);
    return angle.isEmpty
        ? familyName(p.family)
        : '${familyName(p.family)} $angle';
  }

  /// Shows [family] at [tiltId], or at the current tilt if it has one,
  /// else at the tilt nearest in angle. A grid family starts at its first
  /// variant; coming back from a grid restores the last elevation shown.
  /// Does nothing for a family the site does not offer.
  void selectProduct(Family family, {String? tiltId}) {
    Perf.instant('ui', 'select_product', {'family': family.name});
    final site = selectedSite;
    final tilts = tiltsOf(family);
    if (site == null || tilts.isEmpty) return;
    final current = selectedProduct;
    if (current != null && !isWholeVolumeId(current.tiltId))
      _lastRadialTiltId = current.tiltId;
    String pick() {
      if (tiltId != null && tilts.any((t) => t.id == tiltId)) return tiltId;
      if (current == null) return tilts.first.id;
      if (tilts.any((t) => t.id == current.tiltId)) return current.tiltId;
      if (isWholeVolume(tilts.first)) return tilts.first.id;
      final from = tiltsOf(current.family)
          .where((t) => t.id == current.tiltId)
          .firstOrNull;
      if (from != null && isWholeVolume(from)) {
        final last = _lastRadialTiltId;
        return last != null && tilts.any((t) => t.id == last)
            ? last
            : tilts.first.id;
      }
      if (from == null || isLongRange(from)) return tilts.first.id;
      final candidates = tilts.where((t) => !isLongRange(t)).toList();
      if (candidates.isEmpty) return tilts.first.id;
      // Below 0.5° counts as 0.5° here.
      double angle(TiltInfo t) => t.nominalDeg ?? 0.5;
      candidates.sort(
        (a, b) => (angle(a) - angle(from)).abs().compareTo(
          (angle(b) - angle(from)).abs(),
        ),
      );
      return candidates.first.id;
    }

    final String uri;
    try {
      uri = catalog.uriFor(site, family, pick());
    } catch (error) {
      return;
    }
    _resetHdFallback();
    _switchTo(_withHd(uri), site);
  }

  /// Shows the current family at [tiltId].
  void selectTilt(String tiltId) {
    final current = selectedProduct;
    if (current != null) selectProduct(current.family, tiltId: tiltId);
  }

  /// The next tilt up (`delta` > 0) or down, stopping at the ends.
  void stepTilt(int delta) {
    final current = selectedProduct;
    if (current == null) return;
    final tilts = tiltsOf(current.family);
    final i = tilts.indexWhere((t) => t.id == current.tiltId);
    if (i < 0) return;
    final next = (i + delta).clamp(0, tilts.length - 1);
    if (next != i) selectTilt(tilts[next].id);
  }

  /// Whether [previousProduct] has somewhere to go.
  bool get hasPrevious => _previousUri != null;

  /// Back to the product shown before this one at this site (family, tilt
  /// and resolution), like a TV's "last channel".
  void previousProduct() {
    Perf.instant('ui', 'previous_product');
    final uri = _previousUri;
    final site = activeSite;
    if (uri == null || site == null) return;
    _resetHdFallback();
    _switchTo(_withHd(uri), site);
  }

  /// Records what the frame on screen shows (from the view's `onFrame`):
  /// its real elevation, labelling the active tilt, and its VCP.
  void noteFrame(FrameInfo info) {
    final uri = _activeUri;
    final product = uri == null ? null : catalog.productOf(uri);
    var changed = info.vcp != _vcp;
    _vcp = info.vcp;
    final elevation = info.elevationDeg;
    if (product != null && elevation != null) {
      final key = _key(product.site, product.family, product.tiltId);
      changed |= _angles[key] != elevation;
      _angles[key] = elevation;
    }
    if (changed) notifyListeners();
  }

  /// Whether the active product's newest scan is older than the newest seen
  /// at the site by more than its [staleAllowanceSeconds].
  bool get activeIsStale {
    final p = selectedProduct;
    return _pending == null &&
        p != null &&
        _stale.contains(_key(p.site, p.family, p.tiltId));
  }

  /// Whether the active product's newest scan is [staleAfterSeconds] older
  /// than [now] (epoch), or its [staleAllowanceSeconds] for a product that
  /// updates hourly or daily: the radar has gone quiet, or is down. A
  /// source with no frames counts once the server said its directory is
  /// empty.
  bool activeHasNoRecentScans(int now) {
    final active = _active;
    if (_pending != null || active == null || radarCleared) return false;
    if (active.frames.isEmpty) return active.lastUpdate?.noFrames ?? false;
    return now - active.frames.last.scanTimeEpoch.toInt() >
        staleAllowanceSeconds(_updateOf(_activeUri));
  }

  /// The bottom-right status: what is loading (`Switching to KTLX…`,
  /// `Loading Velocity 0.5°…`), why it failed, or that this tilt has no
  /// recent scans; `null` otherwise.
  ({String text, bool error})? get status {
    final site = _pendingSite;
    if (site != null) {
      final name = _pendingIsProduct ? _pendingProductName() : site;
      final failure = switchFailure;
      if (failure != null) return (text: failure.message, error: true);
      return (
        text: _pendingIsProduct ? 'Loading $name…' : 'Switching to $site…',
        error: false,
      );
    }
    if (_activeHeld) {
      final uri = _activeUri;
      final p = uri == null ? null : catalog.productOf(uri);
      return (
        text:
            'Loading ${p == null ? liveSourceLabel(uri ?? '') : '${p.site} ${productLabel(p)}'}…',
        error: false,
      );
    }
    if (activeIsStale) {
      final vcp = _vcp == null ? '' : ' (VCP $_vcp)';
      return (text: 'No recent scans at this tilt$vcp', error: false);
    }
    if (hdFellBack && selectedHasHd)
      return (text: 'HD unavailable, showing standard', error: false);
    return null;
  }

  /// Why the switch failed, in plain words with its details (see
  /// [switchError]); `null` while it hasn't.
  FrameError? get switchFailure {
    final site = _pendingSite;
    final error = _switchError;
    if (site == null || error == null) return null;
    final name = '$site ${_pendingProductName()}';
    final pending = _pending;
    final failure = pending == null
        ? null
        : FrameError.ofLive(pending, name: name);
    return failure ??
        FrameError(
          message: "Couldn't load $name.",
          detail: '$error',
          uri: _pendingUri,
        );
  }

  String _pendingProductName() {
    final uri = _pendingUri;
    final p = uri == null ? null : catalog.productOf(uri);
    return p == null ? liveSourceLabel(uri ?? '') : productLabel(p);
  }

  // -- Switching ----------------------------------------------------------

  @override
  void selectSite(String icao) {
    Perf.instant('ui', 'select_site', {'site': icao});
    final site = icao.trim().toUpperCase();
    if (site == _pendingSite && !_pendingIsProduct) return;
    if (site == activeSite && _active != null) {
      _cancelPending();
      notifyListeners();
      return;
    }
    final String uri;
    try {
      _resetHdFallback();
      uri = _withHd(_uriForSite(site, activeProduct));
    } catch (error) {
      _cancelPending();
      _pendingSite = site;
      _switchError = error;
      notifyListeners();
      return;
    }
    _switchTo(uri, site);
  }

  /// Shows [product] (a standard catalogue name the site offers: `N0Q`) at
  /// site [icao], in HD if the switch is on: an address's radar and product
  /// at once.
  void showProduct(String icao, String product) {
    final site = icao.toUpperCase();
    Perf.instant('ui', 'show_product', {'site': site, 'product': product});
    _resetHdFallback();
    _switchTo(_withHd('live://$site/$product'), site);
  }

  void _switchTo(String uri, String site) {
    if (uri == _pendingUri) return;
    if (uri == _activeUri && _active != null) {
      _cancelPending();
      notifyListeners();
      return;
    }
    _cancelPending();
    final warm = _warm;
    if (warm != null && uri == _warmUri) {
      // Back to the previous product: instant, at its loop position.
      _warmTimer?.cancel();
      _warm = null;
      _warmUri = null;
      _replaceActive(warm, uri);
      return;
    }
    _pendingSite = site;
    _pendingUri = uri;
    _pendingIsProduct = site == activeSite && _active != null;
    if (!_pendingIsProduct) onSiteOpening?.call(site);
    try {
      final controller = _openWatch(
        uri,
        _active?.frameCount ?? defaultFrameCount,
      );
      _pending = controller;
      _pendingGate = _startGate(uri, _onPending);
      controller.addListener(_onPending);
    } catch (error) {
      _switchError = error;
    }
    notifyListeners();
    if (_pending != null) _onPending();
  }

  void _onPending() {
    final pending = _pending;
    if (pending == null) return;
    _checkHd(pending, _pendingUri);
    final emptyChanged = _noteYield(_pendingUri, pending);
    if (pending.frames.isNotEmpty) {
      final gate = _pendingGate!;
      if (!_passes(gate, pending)) {
        gate.arm();
        if (!_pendingHeld) {
          _pendingHeld = true;
          notifyListeners();
        }
        return;
      }
      pending.removeListener(_onPending);
      _pendingGate?.cancel();
      _pendingGate = null;
      _pendingHeld = false;
      final uri = _pendingUri!;
      _pending = null;
      _pendingUri = null;
      _pendingSite = null;
      _switchError = null;
      _replaceActive(pending, uri);
      return;
    }
    final update = pending.lastUpdate;
    final error =
        pending.streamError ??
        update?.error ??
        (update != null && update.offline
            ? 'the server could not be reached'
            : null);
    if (error != _switchError || emptyChanged) {
      _switchError = error;
      notifyListeners();
    }
  }

  /// Makes [next] (watching [uri]) the active source. The old one stays
  /// warm after a product switch at the same site, and is disposed (with
  /// any warm one) after a site switch. Its last sweep stays on screen
  /// until the new one is decoded.
  void _replaceActive(LiveRadarController next, String uri) {
    Perf.instant('ui', 'source_active', {'uri': uri});
    final old = _active;
    final oldUri = _activeUri;
    final sameSite = _siteOf(uri) == _siteOf(oldUri);
    _setActive(next);
    _activeUri = uri;
    _error = null;
    _activeGate?.cancel();
    _activeGate = null;
    _activeHeld = false;
    if (old != null && oldUri != null && sameSite) {
      // Only the resolution changed (HD on or off): the previous product
      // stays what it was.
      if (!_sameChoice(oldUri, uri)) _previousUri = oldUri;
      _keepWarm(old, oldUri);
    } else {
      _previousUri = null;
      _dropWarm();
      old?.dispose();
    }
    _checkStale();
    notifyListeners();
  }

  /// Whether [a] and [b] are the same family and tilt at one site, at any
  /// resolution.
  bool _sameChoice(String a, String b) {
    final pa = catalog.productOf(a);
    final pb = catalog.productOf(b);
    return pa != null &&
        pb != null &&
        pa.site == pb.site &&
        pa.family == pb.family &&
        pa.tiltId == pb.tiltId;
  }

  void _setActive(LiveRadarController next) {
    _active?.removeListener(_checkStaleAndNotify);
    _active = next;
    next.addListener(_checkStaleAndNotify);
  }

  void _keepWarm(LiveRadarController controller, String uri) {
    _dropWarm();
    controller.removeListener(_checkStaleAndNotify);
    _warm = controller;
    _warmUri = uri;
    controller.addListener(_checkStaleAndNotify);
    _warmTimer = Timer(warmFor, () {
      if (_disposed) return;
      _dropWarm();
      notifyListeners();
    });
  }

  void _dropWarm() {
    _warmTimer?.cancel();
    _warmTimer = null;
    final warm = _warm;
    _warm = null;
    _warmUri = null;
    if (warm != null) {
      warm.removeListener(_checkStaleAndNotify);
      warm.dispose();
    }
  }

  void _checkStaleAndNotify() {
    _checkHd(_active, _activeUri);
    final gate = _checkActiveGate();
    if (_checkStale() | gate) notifyListeners();
  }

  /// How often the product [uri] shows updates (every volume for anything
  /// not in the catalogue).
  UpdatePeriod _updateOf(String? uri) {
    final p = uri == null ? null : catalog.productOf(uri);
    if (p == null) return UpdatePeriod.volume;
    final tilts = _productsAt(p.site)
        .where((c) => c.family == p.family)
        .firstOrNull
        ?.tilts;
    return tilts?.where((t) => t.id == p.tiltId).firstOrNull?.update ??
        UpdatePeriod.volume;
  }

  /// A gate for opening [uri] from what is on screen now: the active
  /// product's newest scan and cadence, or the time now and 5 min with
  /// nothing shown.
  _FreshGate _startGate(String uri, VoidCallback onTimeout) {
    final now = clock.now().millisecondsSinceEpoch ~/ 1000;
    final frames = _activeHeld
        ? const <LiveFrameInfo>[]
        : _active?.frames ?? const <LiveFrameInfo>[];
    return _FreshGate(
      refEpoch: frames.isEmpty ? now : frames.last.scanTimeEpoch.toInt(),
      cadence: scanCadenceSeconds(frames),
      slack: switch (_updateOf(uri)) {
        UpdatePeriod.volume => 0,
        final update => staleAllowanceSeconds(update),
      },
      started: clock.now(),
      onTimeout: onTimeout,
    );
  }

  /// Whether [source]'s frames (not empty) may be shown: fresh, or there is
  /// nothing better to wait for.
  bool _passes(_FreshGate gate, LiveRadarController source) {
    if (source.frames.last.scanTimeEpoch.toInt() >= gate.freshFrom ||
        gate.timedOut)
      return true;
    final update = source.lastUpdate;
    if (source.streamError != null ||
        update == null ||
        update.offline ||
        update.error != null)
      return true;
    final listed = update.listedAtEpoch?.toInt();
    return listed != null && listed >= gate.startEpoch - recentListingSeconds;
  }

  /// Updates [_activeHeld] for the initial source; true if it changed.
  bool _checkActiveGate() {
    final gate = _activeGate;
    final active = _active;
    if (gate == null || active == null || active.frames.isEmpty) return false;
    final held = !_passes(gate, active);
    if (held) {
      gate.arm();
    } else {
      gate.cancel();
      _activeGate = null;
    }
    if (held == _activeHeld) return false;
    _activeHeld = held;
    return true;
  }

  /// Updates each site's newest scan and whether the active product is
  /// stale; true if that changed.
  bool _checkStale() {
    for (final (controller, uri) in [
      (_active, _activeUri),
      (_warm, _warmUri),
    ]) {
      final site = _siteOf(uri);
      if (controller == null || site == null || controller.frames.isEmpty)
        continue;
      final newest = controller.frames.last.scanTimeEpoch.toInt();
      if (newest > (_siteNewest[site] ?? 0)) _siteNewest[site] = newest;
    }
    final uri = _activeUri;
    final active = _active;
    final emptyChanged = _noteYield(uri, active);
    final product = uri == null ? null : catalog.productOf(uri);
    if (product == null || active == null || active.frames.isEmpty)
      return emptyChanged;
    final key = _key(product.site, product.family, product.tiltId);
    final newest = active.frames.last.scanTimeEpoch.toInt();
    final stale =
        (_siteNewest[product.site] ?? newest) - newest >
        staleAllowanceSeconds(_updateOf(uri));
    return (stale ? _stale.add(key) : _stale.remove(key)) | emptyChanged;
  }

  void _cancelPending() {
    _pending
      ?..removeListener(_onPending)
      ..dispose();
    _pending = null;
    _pendingUri = null;
    _pendingSite = null;
    _pendingIsProduct = false;
    _switchError = null;
    _pendingGate?.cancel();
    _pendingGate = null;
    _pendingHeld = false;
  }

  @override
  void dispose() {
    _disposed = true;
    _hdRetry?.cancel();
    _cancelPending();
    _activeGate?.cancel();
    _dropWarm();
    _active?.removeListener(_checkStaleAndNotify);
    _active?.dispose();
    super.dispose();
  }
}

/// The bottom-right block: `Switching to KTLX…`, `Loading Velocity 0.5°…`,
/// why that failed, or `No recent scans at this tilt (VCP 35)` above
/// [child]; [child] otherwise.
///
/// With a [SiteStatusScope] above, the radar's own word joins it: while the
/// radar is quiet (no recent scans, or a switch to it failed), its recent
/// notice, cut to one line (`No recent scans · KTBW: "…" (2 h ago)`; a tap
/// opens the full text); and whenever its status says it is not operating,
/// that (`KTBW radar in standby (status 19:00Z)`).
class SwitchStatusLine extends StatefulWidget {
  const SwitchStatusLine({
    super.key,
    required this.controller,
    required this.child,
  });

  final RadarSourceController controller;
  final Widget child;
  @override
  State<SwitchStatusLine> createState() => _SwitchStatusLineState();
}

class _SwitchStatusLineState extends State<SwitchStatusLine> {
  /// Rechecks the scan age against the clock: a radar goes quiet with no
  /// update to say so.
  late final Timer _timer;

  /// The site last reported quiet to the feed.
  String? _reportedQuiet;

  @override
  void initState() {
    super.initState();
    _timer = Timer.periodic(const Duration(seconds: 30), (_) {
      if (mounted) setState(() {});
    });
  }

  @override
  void dispose() {
    _timer.cancel();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final feed = SiteStatusScope.maybeOf(context);
    return ListenableBuilder(
      listenable: widget.controller,
      builder: (context, _) {
        final controller = widget.controller;
        final child = widget.child;
        final now = clock.now().millisecondsSinceEpoch ~/ 1000;
        final switching = controller.switchingTo;
        final failed = switching != null && controller.switchError != null;
        final site = failed ? switching : controller.activeSite;
        final quietByClock =
            switching == null && controller.activeHasNoRecentScans(now);
        final quiet =
            failed ||
            (switching == null && controller.activeIsStale) ||
            quietByClock;
        _reportQuiet(feed, quiet ? site : null);

        var status = controller.status;
        if (status == null && quietByClock)
          status = (text: 'No recent scans', error: false);
        final siteStatus = site == null ? null : feed?.statusOf(site);
        final note = statusNote(siteStatus, quiet: quiet, now: now);

        final failure = failed ? controller.switchFailure : null;
        if (note != null &&
            siteStatus != null &&
            (status == null || !status.error || failed)) {
          if (failure != null) {
            // Both open their own details: the failure's, the notice's.
            return Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.end,
              children: [
                FrameErrorLine(error: failure),
                NoticeLine(text: note, status: siteStatus),
              ],
            );
          }
          final text = status == null ? note : '${status.text} · $note';
          final line = NoticeLine(
            text: text,
            status: siteStatus,
            color: status?.error ?? false ? kInfoErrorColor : kInfoTextColor,
          );
          if (switching != null) return line;
          return Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.end,
            children: [line, const SizedBox(height: 4), child],
          );
        }
        if (status == null) return child;
        if (failure != null) return FrameErrorLine(error: failure);
        if (status.error)
          return InfoBlock(lines: [status.text], color: kInfoErrorColor);
        if (switching != null) return InfoBlock(lines: [status.text]);
        // A stale tilt: the note sits above the usual line.
        return Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.end,
          children: [
            InfoBlock(lines: [status.text]),
            const SizedBox(height: 4),
            child,
          ],
        );
      },
    );
  }

  /// Tells the feed when a site goes quiet, after this frame.
  void _reportQuiet(SiteStatusFeed? feed, String? site) {
    if (site == _reportedQuiet) return;
    _reportedQuiet = site;
    if (feed == null) return;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) feed.quiet(site);
    });
  }
}
