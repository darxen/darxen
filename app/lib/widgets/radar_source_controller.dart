import 'dart:async';

import 'package:flutter/widgets.dart';

import '../src/rust/api/annotation.dart';
import '../src/rust/api/products.dart';
import '../src/rust/api/sites.dart';
import 'live_radar.dart';
import 'radar_info_overlay.dart';
import 'site_layer.dart';

/// Opens a live source: `LiveRadarController.live` in the app, a fake in
/// tests.
typedef LiveControllerFactory = LiveRadarController Function(String uri, int frameCount);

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

  /// The `live://` URI for [family] at [tiltId] on [icao]. Throws when the
  /// site does not offer it.
  String uriFor(String icao, Family family, String tiltId);

  /// The site, family and tilt [uri] shows, if it is a catalogue product.
  ProductRef? productOf(String uri);
}

/// [ProductCatalog] over `api/products.rs`.
class FfiProductCatalog implements ProductCatalog {
  const FfiProductCatalog();

  @override
  List<FamilyInfo> families() => productFamilies();

  @override
  List<ProductChoiceInfo> availableProducts(String icao) {
    try {
      return availableProductsFor(icao);
    } catch (_) {
      return const [];
    }
  }

  @override
  String uriFor(String icao, Family family, String tiltId) =>
      liveUriFor(icao: icao, family: family, tiltId: tiltId);

  @override
  ProductRef? productOf(String uri) => productOfUri(uri: uri);
}

/// `availableProducts` from the bridge (named apart from the interface's).
List<ProductChoiceInfo> availableProductsFor(String icao) => availableProducts(icao: icao);

/// A tilt's label: the real angle once a frame has shown it (`0.5°`), the
/// nominal one with `~` before (`~0.9°`), or `long range`.
String tiltLabel(TiltInfo tilt, double? realDeg) {
  if (tilt.longRange) return 'long range';
  return realDeg != null ? '${realDeg.toStringAsFixed(1)}°' : '~${tilt.nominalDeg.toStringAsFixed(1)}°';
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
class RadarSourceController extends ChangeNotifier implements SitePicker {
  RadarSourceController(
    String initial, {
    LiveControllerFactory? open,
    SiteUriBuilder? uriForSite,
    ProductCatalog? catalog,
    this.defaultFrameCount = 12,
    this.warmFor = const Duration(minutes: 5),
  }) : _open = open ?? ((uri, n) => LiveRadarController.live(uri, frameCount: n)),
       _uriForSite = uriForSite ?? ((icao, p) => liveUriForSite(icao: icao, currentProduct: p)),
       catalog = catalog ?? const FfiProductCatalog(),
       filePath = isLiveUri(initial) ? null : initial {
    if (isLiveUri(initial)) {
      _activeUri = initial;
      try {
        _setActive(_open(initial, defaultFrameCount));
      } catch (error) {
        _error = error;
      }
    }
  }

  final LiveControllerFactory _open;
  final SiteUriBuilder _uriForSite;
  final ProductCatalog catalog;

  /// Frames a new live source keeps when there is no active one to copy.
  final int defaultFrameCount;

  /// How long the previous product keeps watching after a product switch.
  final Duration warmFor;

  /// A product whose newest scan is this much older than the site's newest
  /// (from any product watched) is marked stale: some tilts only update in
  /// some VCPs.
  static const staleAfterSeconds = 20 * 60;

  /// The initial file, directory or `mock://` source, shown until a site is
  /// selected; `null` for a `live://` start.
  final String? filePath;

  LiveRadarController? _active;
  String? _activeUri;
  Object? _error;

  LiveRadarController? _pending;
  String? _pendingUri;
  String? _pendingSite;
  bool _pendingIsProduct = false;
  Object? _switchError;

  LiveRadarController? _warm;
  String? _warmUri;
  Timer? _warmTimer;

  /// The product shown before the current one at this site, for
  /// [previousProduct].
  String? _previousUri;

  bool _sitesVisible = true;
  bool _disposed = false;

  /// Real elevations seen, by `SITE/family/tilt`.
  final _angles = <String, double>{};
  int? _vcp;

  /// Newest scan seen at each site, from any product.
  final _siteNewest = <String, int>{};

  /// `SITE/family/tilt` keys found stale.
  final _stale = <String>{};

  late final List<FamilyInfo> _families = catalog.families();
  final _available = <String, List<ProductChoiceInfo>>{};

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
    if (uri == null) return '';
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
  String familyName(Family family) =>
      _families.firstWhere((f) => f.family == family, orElse: () => _fallbackFamily(family)).displayName;

  FamilyInfo _fallbackFamily(Family family) =>
      FamilyInfo(family: family, displayName: family.name, short: family.name.toUpperCase());

  /// What [selectedSite] offers; empty while a file is shown.
  List<ProductChoiceInfo> get availableProducts {
    final site = selectedSite;
    if (site == null) return const [];
    return _available[site] ??= catalog.availableProducts(site);
  }

  /// The tilts [family] has at [selectedSite], lowest first.
  List<TiltInfo> tiltsOf(Family family) =>
      availableProducts.where((p) => p.family == family).firstOrNull?.tilts ?? const [];

  /// Whether [selectedSite] offers [family].
  bool offers(Family family) => tiltsOf(family).isNotEmpty;

  /// The product being shown or switched to: what the toolbar marks.
  ProductRef? get selectedProduct {
    final uri = _pendingUri ?? _activeUri;
    return uri == null ? null : catalog.productOf(uri);
  }

  /// Whether [selectedSite] is a TDWR.
  bool get selectedIsTdwr => selectedProduct?.tdwr ?? false;

  String _key(String site, Family family, String tiltId) => '$site/${family.name}/$tiltId';

  /// The real elevation of [tiltId] for [family] at [selectedSite], once a
  /// frame of it has been shown.
  double? realAngle(Family family, String tiltId) {
    final site = selectedSite;
    return site == null ? null : _angles[_key(site, family, tiltId)];
  }

  /// [tiltLabel] for [tilt] of [family] at the selected site.
  String labelOfTilt(Family family, TiltInfo tilt) => tiltLabel(tilt, realAngle(family, tilt.id));

  /// Whether [tiltId] of [family] was found stale at the selected site.
  bool isStale(Family family, String tiltId) {
    final site = selectedSite;
    return site != null && _stale.contains(_key(site, family, tiltId));
  }

  /// `Velocity 0.5°`, `Reflectivity long range`.
  String productLabel(ProductRef p) {
    final tilt = tiltsOf(p.family).where((t) => t.id == p.tiltId).firstOrNull;
    final angle = tilt == null ? p.tiltId : labelOfTilt(p.family, tilt);
    return '${familyName(p.family)} $angle';
  }

  /// Shows [family] at [tiltId], or at the current tilt if it has one,
  /// else at the tilt nearest in angle. Does nothing for a family the site
  /// does not offer.
  void selectProduct(Family family, {String? tiltId}) {
    final site = selectedSite;
    final tilts = tiltsOf(family);
    if (site == null || tilts.isEmpty) return;
    final current = selectedProduct;
    String pick() {
      if (tiltId != null && tilts.any((t) => t.id == tiltId)) return tiltId;
      if (current == null) return tilts.first.id;
      if (tilts.any((t) => t.id == current.tiltId)) return current.tiltId;
      final from = tiltsOf(current.family).where((t) => t.id == current.tiltId).firstOrNull;
      if (from == null || from.longRange) return tilts.first.id;
      final candidates = tilts.where((t) => !t.longRange).toList();
      if (candidates.isEmpty) return tilts.first.id;
      candidates.sort(
        (a, b) => (a.nominalDeg - from.nominalDeg).abs().compareTo((b.nominalDeg - from.nominalDeg).abs()),
      );
      return candidates.first.id;
    }

    final String uri;
    try {
      uri = catalog.uriFor(site, family, pick());
    } catch (error) {
      return;
    }
    _switchTo(uri, site);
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
    final uri = _previousUri;
    final site = activeSite;
    if (uri != null && site != null) _switchTo(uri, site);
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

  /// Whether the active product's newest scan is [staleAfterSeconds] older
  /// than the newest seen at the site.
  bool get activeIsStale {
    final p = selectedProduct;
    return _pending == null && p != null && _stale.contains(_key(p.site, p.family, p.tiltId));
  }

  /// The bottom-right status: what is loading (`Switching to KTLX…`,
  /// `Loading Velocity 0.5°…`), why it failed, or that this tilt has no
  /// recent scans; `null` otherwise.
  ({String text, bool error})? get status {
    final site = _pendingSite;
    if (site != null) {
      final name = _pendingIsProduct ? _pendingProductName() : site;
      final error = _switchError;
      if (error != null) return (text: '$name: $error', error: true);
      return (text: _pendingIsProduct ? 'Loading $name…' : 'Switching to $site…', error: false);
    }
    if (activeIsStale) {
      final vcp = _vcp == null ? '' : ' (VCP $_vcp)';
      return (text: 'No recent scans at this tilt$vcp', error: false);
    }
    return null;
  }

  String _pendingProductName() {
    final uri = _pendingUri;
    final p = uri == null ? null : catalog.productOf(uri);
    return p == null ? liveSourceLabel(uri ?? '') : productLabel(p);
  }

  // -- Switching ----------------------------------------------------------

  @override
  void selectSite(String icao) {
    final site = icao.trim().toUpperCase();
    if (site == _pendingSite && !_pendingIsProduct) return;
    if (site == activeSite && _active != null) {
      _cancelPending();
      notifyListeners();
      return;
    }
    final String uri;
    try {
      uri = _uriForSite(site, activeProduct);
    } catch (error) {
      _cancelPending();
      _pendingSite = site;
      _switchError = error;
      notifyListeners();
      return;
    }
    _switchTo(uri, site);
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
    try {
      final controller = _open(uri, _active?.frameCount ?? defaultFrameCount);
      _pending = controller;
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
    if (pending.frames.isNotEmpty) {
      pending.removeListener(_onPending);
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
        (update != null && update.offline ? 'the server could not be reached' : null);
    if (error != _switchError) {
      _switchError = error;
      notifyListeners();
    }
  }

  /// Makes [next] (watching [uri]) the active source. The old one stays
  /// warm after a product switch at the same site, and is disposed (with
  /// any warm one) after a site switch. Its last sweep stays on screen
  /// until the new one is decoded.
  void _replaceActive(LiveRadarController next, String uri) {
    final old = _active;
    final oldUri = _activeUri;
    final sameSite = _siteOf(uri) == _siteOf(oldUri);
    _setActive(next);
    _activeUri = uri;
    _error = null;
    if (old != null && oldUri != null && sameSite) {
      _previousUri = oldUri;
      _keepWarm(old, oldUri);
    } else {
      _previousUri = null;
      _dropWarm();
      old?.dispose();
    }
    _checkStale();
    notifyListeners();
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
    if (_checkStale()) notifyListeners();
  }

  /// Updates each site's newest scan and whether the active product is
  /// stale; true if that changed.
  bool _checkStale() {
    for (final (controller, uri) in [(_active, _activeUri), (_warm, _warmUri)]) {
      final site = _siteOf(uri);
      if (controller == null || site == null || controller.frames.isEmpty) continue;
      final newest = controller.frames.last.scanTimeEpoch.toInt();
      if (newest > (_siteNewest[site] ?? 0)) _siteNewest[site] = newest;
    }
    final uri = _activeUri;
    final active = _active;
    final product = uri == null ? null : catalog.productOf(uri);
    if (product == null || active == null || active.frames.isEmpty) return false;
    final key = _key(product.site, product.family, product.tiltId);
    final newest = active.frames.last.scanTimeEpoch.toInt();
    final stale = (_siteNewest[product.site] ?? newest) - newest > staleAfterSeconds;
    return stale ? _stale.add(key) : _stale.remove(key);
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
  }

  @override
  void dispose() {
    _disposed = true;
    _cancelPending();
    _dropWarm();
    _active?.removeListener(_checkStaleAndNotify);
    _active?.dispose();
    super.dispose();
  }
}

/// The bottom-right block: `Switching to KTLX…`, `Loading Velocity 0.5°…`,
/// why that failed, or `No recent scans at this tilt (VCP 35)` above
/// [child]; [child] otherwise.
class SwitchStatusLine extends StatelessWidget {
  const SwitchStatusLine({super.key, required this.controller, required this.child});

  final RadarSourceController controller;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    return ListenableBuilder(
      listenable: controller,
      builder: (context, _) {
        final status = controller.status;
        if (status == null) return child;
        if (status.error) return InfoBlock(lines: [status.text], color: kInfoErrorColor);
        if (controller.switchingTo != null) return InfoBlock(lines: [status.text]);
        // A stale tilt: the note sits above the usual line.
        return Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.end,
          children: [InfoBlock(lines: [status.text]), const SizedBox(height: 4), child],
        );
      },
    );
  }
}
