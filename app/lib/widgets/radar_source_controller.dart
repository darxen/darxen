import 'package:flutter/widgets.dart';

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

/// What the app shows and which radar site it switches to.
///
/// Holds the [active] live controller (or, until a site is picked, the
/// initial [filePath]) and, during a switch, the [pending] one:
///
/// 1. [selectSite] opens the new site's source with the product closest to
///    the current one, keeping the frame count.
/// 2. The old source stays on screen while the new one has no frames;
///    [switchingTo] names the site meanwhile, and [switchError] says why it
///    has none if it fails.
/// 3. Once the new source lists frames it becomes [active] and the old one
///    is disposed (stopping its watch). The views keep the old sweep on
///    screen until the new one is decoded, then recentre on the new radar.
///
/// Selecting the active site cancels a switch in flight; selecting the site
/// already being switched to does nothing.
class RadarSourceController extends ChangeNotifier implements SitePicker {
  RadarSourceController(
    String initial, {
    LiveControllerFactory? open,
    SiteUriBuilder? uriForSite,
    this.defaultFrameCount = 12,
  }) : _open = open ?? ((uri, n) => LiveRadarController.live(uri, frameCount: n)),
       _uriForSite = uriForSite ?? ((icao, p) => liveUriForSite(icao: icao, currentProduct: p)),
       filePath = isLiveUri(initial) ? null : initial {
    if (isLiveUri(initial)) {
      try {
        _active = _open(initial, defaultFrameCount);
        _activeUri = initial;
      } catch (error) {
        _error = error;
        _activeUri = initial;
      }
    }
  }

  final LiveControllerFactory _open;
  final SiteUriBuilder _uriForSite;

  /// Frames a new live source keeps when there is no active one to copy.
  final int defaultFrameCount;

  /// The initial file, directory or `mock://` source, shown until a site is
  /// selected; `null` for a `live://` start.
  final String? filePath;

  LiveRadarController? _active;
  String? _activeUri;
  Object? _error;

  LiveRadarController? _pending;
  String? _pendingUri;
  String? _pendingSite;
  Object? _switchError;

  bool _sitesVisible = true;

  /// The live source on screen; `null` while the initial file is shown (or
  /// the initial URI was invalid: see [error]).
  LiveRadarController? get active => _active;

  /// The URI [active] watches.
  String? get activeUri => _activeUri;

  /// Why the initial `live://` URI could not be opened.
  Object? get error => _error;

  /// The source being switched to, until it has frames.
  LiveRadarController? get pending => _pending;

  /// The site being switched to, upper case, until its frames arrive.
  String? get switchingTo => _pendingSite;

  /// Why the switch to [switchingTo] has nothing to show (e.g. the radar is
  /// down); the old picture stays meanwhile.
  Object? get switchError => _switchError;

  /// The active site, upper case: `KTBW`.
  String? get activeSite {
    final uri = _activeUri;
    if (uri == null) return null;
    final label = liveSourceLabel(uri);
    return label.isEmpty ? null : label.split(' ').first;
  }

  /// The active product as given in its URI (`N0Q`), or empty for none.
  String get activeProduct {
    final uri = _activeUri;
    if (uri == null) return '';
    final parts = liveSourceLabel(uri).split(' ');
    return parts.length > 1 ? parts[1] : '';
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

  @override
  void selectSite(String icao) {
    final site = icao.trim().toUpperCase();
    if (site == _pendingSite) return;
    if (site == activeSite && _active != null) {
      _cancelPending();
      notifyListeners();
      return;
    }
    _cancelPending();
    _pendingSite = site;
    try {
      final uri = _uriForSite(site, activeProduct);
      final controller = _open(uri, _active?.frameCount ?? defaultFrameCount);
      _pending = controller;
      _pendingUri = uri;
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
      _promote(pending);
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

  void _promote(LiveRadarController next) {
    next.removeListener(_onPending);
    final old = _active;
    _active = next;
    _activeUri = _pendingUri;
    _error = null;
    _pending = null;
    _pendingUri = null;
    _pendingSite = null;
    _switchError = null;
    notifyListeners();
    // Stops the old watch (releasing the FTP connection once idle). Its
    // last sweep stays on screen until the new one is decoded.
    old?.dispose();
  }

  void _cancelPending() {
    _pending
      ?..removeListener(_onPending)
      ..dispose();
    _pending = null;
    _pendingUri = null;
    _pendingSite = null;
    _switchError = null;
  }

  @override
  void dispose() {
    _cancelPending();
    _active?.dispose();
    super.dispose();
  }
}

/// The bottom-right block during a site switch: `Switching to KTLX…`, or
/// why it failed; [child] otherwise.
class SwitchStatusLine extends StatelessWidget {
  const SwitchStatusLine({super.key, required this.controller, required this.child});

  final RadarSourceController controller;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    return ListenableBuilder(
      listenable: controller,
      builder: (context, _) {
        final site = controller.switchingTo;
        if (site == null) return child;
        final error = controller.switchError;
        return error == null
            ? InfoBlock(lines: ['Switching to $site…'])
            : InfoBlock(lines: ['$site: $error'], color: kInfoErrorColor);
      },
    );
  }
}
