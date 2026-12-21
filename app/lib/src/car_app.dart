import 'dart:async';

import 'package:flutter/foundation.dart' show mapEquals;
import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../widgets/frame_errors.dart' show FrameErrorDetailsScope;
import '../widgets/live_radar.dart';
import '../widgets/location_layer.dart';
import '../widgets/radar_info_overlay.dart';
import '../widgets/radar_loop.dart';
import '../widgets/radar_source_controller.dart' show RadarSourceController;
import '../widgets/radar_viewport.dart' show MapCommands, MapCommandScope;
import '../widgets/site_layer.dart' show SitePicker, SitePickerScope;
import 'rust/api/annotation.dart';
import 'rust/api/products.dart';
import 'location_service.dart';
import 'site_directory.dart' show distanceKm;
import 'startup_controller.dart';

/// The channel between the Android Auto screen (`DarxenCarScreen.kt`) and
/// [CarController].
///
/// Kotlin → Dart, sizes and positions in the car surface's physical pixels:
/// * `onVisibleAreaChanged {left, top, right, bottom}`: the part of the
///   surface the host's controls leave clear;
/// * `onScroll {dx, dy}`: a touchpad or touchscreen drag, as Android's
///   `GestureDetector` gives it (the distance moved since the last one,
///   reversed: a drag to the left is positive `dx`);
/// * `onScale {focusX, focusY, scaleFactor}`: a pinch (focus −1 when the
///   host has none, as for rotary zoom);
/// * `onClick {x, y}`: a tap on a touchscreen (a radar pip switches site);
/// * `zoomBy {factor}`, `cycleProduct`, `toggleLoop`, `followLocation`: the
///   action strip's buttons.
///
/// Dart → Kotlin: `state {site, product, playing, message, summary,
/// detail}` after every change, so the screen relabels its buttons and
/// fills its card (each call above answers with the same map): `product`
/// is the product button's label, `summary` the radar and tilt
/// (`KTBW · Reflectivity 0.5°`), `detail` the newest scan
/// (`2:18 PM · max 40 dBZ`).
const carChannel = MethodChannel('org.darxen.darxen/car');

/// The products the car's product button cycles through, and their labels.
const carFamilies = {
  Family.reflectivity: 'Reflectivity',
  Family.velocity: 'Velocity',
  Family.stormRelativeVelocity: 'SRV',
  Family.correlationCoefficient: 'CC',
};

/// Shown on the car display when there is no radar to show yet.
const carNoRadarMessage =
    'Open Darxen on your phone to grant location or pick a radar';

/// Zoom factor of the car's `+` button (`−` is its inverse).
const carZoomStep = 1.4;

/// How often the car display looks again, while it shows
/// [carNoRadarMessage], for a radar or location permission the phone app
/// got since (the two engines share preferences, not listeners).
const carRecheckEvery = Duration(seconds: 2);

/// How often the car display reads the phone app's HD and Smooth switches
/// again (the car has neither of its own: `HdPolicy.car`).
const carHdCheckEvery = Duration(seconds: 30);

/// How far the car moves from where the driver picked a radar by hand
/// before following the nearest radar again.
const carManualPickHoldKm = 75.0;

/// The car display's overlay profile: the compact HUD
/// ([AnnotationConfigEdits.compactHud]: the legend in the bottom-left
/// corner; in the bottom-right one, the loop position and scan clock only
/// while looping, and `offline`) in local time. The site, product and
/// newest scan go on the host's card instead ([CarController.state]).
AnnotationConfig carAnnotationConfig(AnnotationConfig base) => base.copyWith(
  time: TimeDisplay.local,
  showSite: false,
  showTimes: false,
  showProduct: false,
  showLegend: true,
);

/// The car display's state and its commands: one [StartupController]
/// (shared preferences with the phone app) drives the radar, and the host's
/// controls arrive over [channel].
///
/// In the car the radar follows the driver: with no radar remembered it
/// opens the one nearest the location (if the phone app has been granted
/// it), and a nearer radar along the way is switched to, whoever chose the
/// one shown on the phone. A radar the driver picks on the car screen holds
/// until the car has moved [carManualPickHoldKm] from where it was picked,
/// or the location button is pressed.
class CarController extends ChangeNotifier {
  CarController({
    required this.startup,
    MethodChannel? channel,
    this.localZone = systemZoneAt,
  }) : channel = channel ?? carChannel;

  final StartupController startup;
  final MethodChannel channel;

  /// The viewer's zone, for the card's scan time.
  final LocalZoneAt localZone;

  /// The map's marker taps: a radar picked by hand ([pickedByHand]).
  late final SitePicker picker = _CarSitePicker(this);

  /// Whether a radar picked on the car screen holds off following the
  /// nearest one.
  bool get pickedByHand => _pickedByHand;
  bool _pickedByHand = false;

  /// Where it was picked: the fix then, or the first one after.
  ({double lat, double lon})? _pickedAt;

  /// The newest scan drawn, for the card: the source it came from and its
  /// header.
  (String, FrameInfo)? _newest;

  /// Pans and zooms the map.
  final map = MapCommands();

  /// The loop view, for its player.
  final loopKey = GlobalKey<RadarLoopViewState>();

  /// The unobscured part of the surface, physical pixels (`null`: all).
  Rect? get visibleArea => _visibleArea;
  Rect? _visibleArea;

  Map<String, Object?>? _sent;
  bool _disposed = false;

  /// The radar source controller listened to: a finished site switch
  /// changes its active radar, which the display must follow at once (the
  /// one it showed is disposed).
  RadarSourceController? _sources;

  /// Why nothing is shown, once there is nothing to wait for.
  String? get message => _message;
  String? _message;

  /// Looks again for a radar every [carRecheckEvery] while [message] shows.
  Timer? _recheckTimer;
  bool _rechecking = false;

  /// The location permission when last looked at, so a new grant is
  /// noticed once.
  LocationStatus? _seenStatus;

  /// The car screen coming back (from another car app, or the host's home
  /// screen): look again at once.
  AppLifecycleListener? _lifecycle;

  /// Follows the phone app's HD and Smooth switches ([carHdCheckEvery]).
  Timer? _hdTimer;

  void _setMessage(String? message) {
    _message = message;
    if (message == null) {
      _recheckTimer?.cancel();
      _recheckTimer = null;
    } else {
      _recheckTimer ??= Timer.periodic(
        carRecheckEvery,
        (_) => unawaited(recheck()),
      );
    }
  }

  /// Listens to the host and opens a radar.
  Future<void> start() async {
    channel.setMethodCallHandler(_handle);
    startup.addListener(_onStartup);
    _lifecycle = AppLifecycleListener(
      onResume: () {
        unawaited(recheck());
        unawaited(startup.followSavedHd());
        unawaited(startup.followSavedSmooth());
      },
    );
    _hdTimer = Timer.periodic(carHdCheckEvery, (_) {
      unawaited(startup.followSavedHd());
      unawaited(startup.followSavedSmooth());
    });
    await startup.start();
    if (_disposed) return;
    _watchSources();
    if (startup.phase == StartupPhase.national) {
      // First run in the car: only a permission the phone already has can
      // help (the car shows no permission prompt).
      _seenStatus = await startup.location.status();
      if (_seenStatus == LocationStatus.granted) {
        await startup.useMyLocation();
      }
      if (_disposed) return;
      if (!_hasRadar) _setMessage(carNoRadarMessage);
    }
    _changed();
  }

  bool get _hasRadar =>
      startup.sources?.active != null || startup.sources?.switchingTo != null;

  /// While [message] shows: opens the radar chosen on the phone since, or
  /// the nearest one once the phone app has been granted location.
  Future<void> recheck() async {
    if (_message == null || _rechecking || _disposed) return;
    final lifecycle = WidgetsBinding.instance.lifecycleState;
    if (lifecycle == AppLifecycleState.paused ||
        lifecycle == AppLifecycleState.hidden)
      return; // off the car screen: the resume looks again
    _rechecking = true;
    try {
      if (!await startup.reloadRemembered()) {
        if (_disposed) return;
        final status = await startup.location.status();
        final granted =
            status == LocationStatus.granted &&
            _seenStatus != LocationStatus.granted;
        _seenStatus = status;
        if (granted && !_disposed) await startup.useMyLocation();
      }
      if (!_disposed && _hasRadar) _setMessage(null);
    } finally {
      _rechecking = false;
      _changed();
    }
  }

  void _watchSources() {
    final sources = startup.sources;
    if (identical(sources, _sources)) return;
    _sources?.removeListener(_changed);
    _sources = sources?..addListener(_changed);
  }

  void _onStartup() {
    _watchSources();
    // Along the way, a nearer radar is switched to (not just suggested).
    if (startup.suggestion != null && !_holdsPick()) startup.acceptSuggestion();
    if (_hasRadar) _setMessage(null);
    _changed();
  }

  /// The driver picked [icao] on the car screen.
  void _pick(String icao) {
    final f = startup.fix.value;
    _pickedByHand = true;
    _pickedAt = f == null ? null : (lat: f.lat, lon: f.lon);
    startup.sources?.selectSite(icao);
  }

  /// Whether a radar picked by hand still holds: until the car has moved
  /// [carManualPickHoldKm] from where it was picked.
  bool _holdsPick() {
    if (!_pickedByHand) return false;
    final f = startup.fix.value;
    final at = _pickedAt;
    if (f == null) return true;
    if (at == null) {
      _pickedAt = (lat: f.lat, lon: f.lon);
      return true;
    }
    if (distanceKm(f.lat, f.lon, at.lat, at.lon) < carManualPickHoldKm)
      return true;
    _pickedByHand = false;
    _pickedAt = null;
    return false;
  }

  /// A frame drawn: the newest scan's header fills the card.
  void noteFrame(FrameInfo info) {
    final uri = startup.sources?.activeUri;
    if (uri == null) return;
    final newest = _newest;
    if (newest != null &&
        newest.$1 == uri &&
        newest.$2.volumeScanEpoch.toInt() > info.volumeScanEpoch.toInt())
      return;
    _newest = (uri, info);
    _send();
  }

  double get _dpr =>
      WidgetsBinding
          .instance
          .platformDispatcher
          .implicitView
          ?.devicePixelRatio ??
      1.0;

  /// The playing loop's player, once the radar is shown.
  RadarLoopPlayer? get player => loopKey.currentState?.player;

  /// What the car's buttons and card show.
  Map<String, Object?> get state {
    final sources = startup.sources;
    final family = sources?.selectedProduct?.family;
    final site = sources?.selectedSite;
    final name = family == null
        ? null
        : carFamilies[family] ?? sources!.familyName(family);
    // The header of the scan shown, once it is the active source's.
    final newest = _newest;
    final info =
        newest != null &&
            newest.$1 == sources?.activeUri &&
            sources?.switchingTo == null
        ? newest.$2
        : null;
    final tilt = info?.elevationDeg;
    final latest =
        sources?.active?.frames.lastOrNull?.scanTimeEpoch.toInt() ??
        info?.volumeScanEpoch.toInt();
    return {
      'site': site,
      'product': name,
      'playing': player?.playing ?? false,
      'message': _message,
      'summary': site == null
          ? null
          : [
              site,
              if (name != null)
                tilt == null ? name : '$name ${tilt.toStringAsFixed(1)}°',
            ].join(' · '),
      'detail': latest == null
          ? null
          : [
              scanClock(latest, TimeDisplay.local, localZone: localZone),
              ?_maxLabel(info),
            ].join(' · '),
    };
  }

  /// `max 40 dBZ`, `max 52 kt` (inbound or outbound, whichever is
  /// stronger), `max 33 kft`, `max 26 kg/m²`, `max 0.6 in`,
  /// `max 1.90 in/h`; `null` for products without
  /// one.
  static String? _maxLabel(FrameInfo? info) {
    final dbz = info?.maxDbz;
    if (dbz != null) return 'max ${dbz.round()} dBZ';
    final tops = info?.maxEchoTopKft;
    if (tops != null) return 'max ${tops.round()} kft';
    final vil = info?.maxVilKgPerM2;
    if (vil != null) return 'max ${vil.round()} kg/m²';
    final inches = info?.maxPrecipIn;
    if (inches != null) return 'max ${inches.toStringAsFixed(1)} in';
    final rate = info?.maxRateInPerH;
    if (rate != null) return 'max ${rate.toStringAsFixed(2)} in/h';
    final inbound = info?.maxInboundKt;
    final outbound = info?.maxOutboundKt;
    if (inbound == null && outbound == null) return null;
    final kt = [?inbound?.abs(), ?outbound].reduce((a, b) => a > b ? a : b);
    return 'max ${kt.round()} kt';
  }

  void _changed() {
    if (_disposed) return;
    notifyListeners();
    _send();
  }

  /// Tells the car screen, when anything it shows changed.
  void _send() {
    if (_disposed) return;
    final state = this.state;
    if (_sent != null && mapEquals(_sent, state)) return;
    _sent = state;
    unawaited(
      channel.invokeMethod<void>('state', state).catchError((Object _) {}),
    );
  }

  Future<Object?> _handle(MethodCall call) async {
    final args = (call.arguments as Map?)?.cast<String, Object?>() ?? const {};
    double arg(String name, [double fallback = 0]) =>
        (args[name] as num?)?.toDouble() ?? fallback;
    final dpr = _dpr;
    switch (call.method) {
      case 'onVisibleAreaChanged':
        _visibleArea = Rect.fromLTRB(
          arg('left'),
          arg('top'),
          arg('right'),
          arg('bottom'),
        );
      case 'onScroll':
        map.panBy(Offset(-arg('dx'), -arg('dy')) / dpr);
      case 'onScale':
        final x = arg('focusX', -1);
        final y = arg('focusY', -1);
        map.zoomBy(
          arg('scaleFactor', 1),
          focalPoint: x < 0 || y < 0 ? _visibleCentre() : Offset(x, y) / dpr,
        );
      case 'onClick':
        _tap(Offset(arg('x'), arg('y')) / dpr);
      case 'zoomBy':
        map.zoomBy(arg('factor', 1), focalPoint: _visibleCentre());
      case 'cycleProduct':
        cycleProduct();
      case 'toggleLoop':
        toggleLoop();
      case 'followLocation':
        await followLocation();
      default:
        throw MissingPluginException('car: no method ${call.method}');
    }
    _changed();
    return state;
  }

  /// The visible area's centre in logical pixels (`null`: the map's).
  Offset? _visibleCentre() {
    final area = _visibleArea;
    return area == null || area.isEmpty ? null : area.center / _dpr;
  }

  /// A tap where the driver touched: the map's own tap handling decides
  /// (a radar pip switches site).
  void _tap(Offset position) {
    const pointer = 0x0a17;
    final binding = GestureBinding.instance;
    binding.handlePointerEvent(
      PointerDownEvent(pointer: pointer, position: position),
    );
    binding.handlePointerEvent(
      PointerUpEvent(pointer: pointer, position: position),
    );
  }

  /// The next of [carFamilies] the radar offers.
  void cycleProduct() {
    final sources = startup.sources;
    final current = sources?.selectedProduct?.family;
    if (sources == null || current == null) return;
    final order = carFamilies.keys.toList();
    final at = order.indexOf(current);
    for (var i = 1; i <= order.length; i++) {
      final next = order[(at + i) % order.length];
      if (next == current) return;
      if (sources.offers(next)) return sources.selectProduct(next);
    }
  }

  /// Plays the loop, or stops it and follows the newest scan again.
  void toggleLoop() {
    final player = this.player;
    if (player == null) return;
    player.playing ? player.goLive() : player.play();
  }

  /// Centres the location (fetching a fresh one), or finds it and opens the
  /// nearest radar.
  ///
  /// It also ends a radar picked by hand: the nearest radar is followed
  /// again.
  Future<void> followLocation() async {
    _pickedByHand = false;
    _pickedAt = null;
    if (startup.fix.value == null) {
      await startup.useMyLocation();
      if (!_disposed && !_hasRadar) _setMessage(carNoRadarMessage);
    } else {
      await startup.refreshFix();
    }
    startup.recenterOnLocation();
  }

  @override
  void dispose() {
    _disposed = true;
    _recheckTimer?.cancel();
    _hdTimer?.cancel();
    _lifecycle?.dispose();
    channel.setMethodCallHandler(null);
    startup.removeListener(_onStartup);
    _sources?.removeListener(_changed);
    startup.dispose();
    super.dispose();
  }
}

/// The car display: the live radar, its map and overlay, and the location
/// dot, filling the surface. The phone's product toolbar and loop bar are
/// left out (the host draws its own controls over the map), and the
/// overlay's corners keep inside [CarController.visibleArea].
class CarRadarApp extends StatelessWidget {
  const CarRadarApp({
    super.key,
    required this.controller,
    required this.config,
  });

  final CarController controller;
  final ValueNotifier<AnnotationConfig> config;

  static const background = Color(0xFF101418);

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: 'Darxen',
      debugShowCheckedModeBanner: false,
      // A glance is all the car gets: failures show their short message
      // without details.
      home: FrameErrorDetailsScope(
        enabled: false,
        child: ColoredBox(
          color: background,
          child: ListenableBuilder(
            listenable: controller,
            builder: (context, _) => _body(context),
          ),
        ),
      ),
    );
  }

  Widget _body(BuildContext context) {
    final startup = controller.startup;
    final sources = startup.sources;
    final active = sources?.active;
    final insets = _insets(context);
    if (sources == null || active == null) {
      final text =
          controller.message ??
          startup.welcomeMessage ??
          (startup.locating ? 'Finding your location…' : '');
      return Padding(
        padding: insets,
        child: Center(
          child: Text(
            text,
            key: const Key('carMessage'),
            textAlign: TextAlign.center,
            style: infoTextStyle.copyWith(fontSize: 20),
          ),
        ),
      );
    }
    return LocationScope(
      location: startup.fix,
      recenter: startup.recenterRequests,
      // A tap on a radar's marker switches to it.
      child: SitePickerScope(
        picker: controller.picker,
        child: MapCommandScope(
          commands: controller.map,
          child: InfoInsets(
            insets: insets,
            child: LiveRadarViewport(
              key: const ValueKey('car-live'),
              controller: active,
              config: config,
              sourceController: sources,
              showControls: false,
              loopKey: controller.loopKey,
              onFrame: (frame) => controller.noteFrame(frame.info),
            ),
          ),
        ),
      ),
    );
  }

  /// [CarController.visibleArea] as insets in logical pixels.
  EdgeInsets _insets(BuildContext context) {
    final area = controller.visibleArea;
    if (area == null) return EdgeInsets.zero;
    final dpr = MediaQuery.devicePixelRatioOf(context);
    final size = MediaQuery.sizeOf(context) * dpr;
    return EdgeInsets.fromLTRB(
      area.left.clamp(0, size.width) / dpr,
      area.top.clamp(0, size.height) / dpr,
      (size.width - area.right).clamp(0, size.width) / dpr,
      (size.height - area.bottom).clamp(0, size.height) / dpr,
    );
  }
}

/// The car's marker taps: the radar source controller's, noting that the
/// driver picked a radar by hand.
class _CarSitePicker implements SitePicker {
  _CarSitePicker(this.car);

  final CarController car;
  SitePicker? get _sources => car.startup.sources;

  @override
  bool get sitesVisible => _sources?.sitesVisible ?? true;

  @override
  void toggleSites() => _sources?.toggleSites();

  @override
  String? get selectedSite => _sources?.selectedSite;

  @override
  void selectSite(String icao) => car._pick(icao);

  // Listens to the controller, which follows the sources.
  @override
  void addListener(VoidCallback listener) => car.addListener(listener);

  @override
  void removeListener(VoidCallback listener) => car.removeListener(listener);
}
