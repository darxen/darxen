import 'dart:async';

import 'package:flutter/foundation.dart' show kIsWeb;
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import 'src/app_location.dart';
import 'src/app_navigation.dart';
import 'src/app_prefs.dart';
import 'src/browser_address.dart';
import 'src/car_app.dart';
import 'src/error_handling.dart';
import 'src/hd_policy.dart';
import 'src/licenses.dart';
import 'src/perf.dart';
import 'src/location_service.dart';
import 'src/shortcut_keys.dart';
import 'src/site_directory.dart';
import 'src/replay.dart';
import 'src/site_status.dart';
import 'src/startup_controller.dart';
import 'src/storm3d_feed.dart';
import 'src/storm_feed.dart';
import 'src/updates.dart';
import 'src/warning_feed.dart';

import 'src/rust/api/animation.dart';
import 'src/rust/api/annotation.dart';
import 'src/rust/api/live.dart' show LiveErrorKind;
import 'src/rust/frb_generated.dart';
import 'widgets/frame_errors.dart';
import 'widgets/live_radar.dart';
import 'widgets/location_layer.dart';
import 'widgets/my_location_button.dart';
import 'widgets/loop_control_bar.dart' show kLoopBarHeight;
import 'widgets/national_map_view.dart';
import 'widgets/product_toolbar.dart';
import 'widgets/radar_chooser.dart';
import 'widgets/radar_info_overlay.dart';
import 'widgets/radar_loop.dart';
import 'widgets/radar_source_controller.dart';
import 'widgets/radar_viewport.dart' show MapViewHandoff, MapViewHandoffScope;
import 'widgets/site_layer.dart';
import 'widgets/site_switch_banner.dart';
import 'widgets/welcome_card.dart';

/// Choose the product with `--dart-define=RADAR_FILE=...`:
/// * a Level III file path;
/// * `live://<site>[/<product>]` (e.g. `live://KTBW/N0Q`): the newest scans
///   from the NWS server, watched in the background and cached on disk so
///   restarts and offline runs reuse them (see `setRadarCacheDir`). The view
///   follows each new scan as it arrives;
/// * a directory of Level III files (e.g. `sample_data`): its most common
///   site and product, played as a loop;
/// * `mock://`, a synthetic frame generated in Rust.
///
/// Without it (the normal app), the last radar shown opens, or on first
/// launch a national map asks for a radar: by location, by search (`/`) or
/// by clicking one.
///
/// Loops play with Space, step with ←/→, change speed with `-`/`+` and
/// length with `[`/`]`. Click a radar site on the map to switch to it (live);
/// `S` shows or hides the sites. Live sources get a product toolbar: `1`–`8`
/// pick a product, PageUp / PageDown the tilt, `` ` `` the previous product.
const radarFile = String.fromEnvironment('RADAR_FILE');

/// Times in the overlay: `--dart-define=TIME_DISPLAY=both|utc|local`
/// (default both). The `T` key cycles them at run time and `L` toggles the
/// colour legend.
const timeDisplay = String.fromEnvironment(
  'TIME_DISPLAY',
  defaultValue: 'both',
);

/// SAILS repeats labelled in the overlay and dotted on the timeline:
/// `--dart-define=SHOW_SAILS=true` (default off).
const showSails = bool.fromEnvironment('SHOW_SAILS');

Future<void> main() async {
  Perf.boot();
  installErrorHandling();
  usePathAddresses();
  await Perf.span('startup', 'rust.init', RustLib.init);
  // Profiling (off unless `DARXEN_PROFILE`): Rust's spans, frame timings.
  Perf.start();
  // The About screen's license page: Darxen's, the font's, the data credits
  // and the Rust crates', read when it opens.
  registerLicenses();
  // An archived event replayed as live (`DARXEN_ARCHIVE`, `DARXEN_CLOCK`),
  // before anything fetches.
  configureReplay();
  final event = replayEvent;
  // Until a settings screen exists, the overlay config lives here.
  final config = ValueNotifier(
    defaultAnnotationConfig().copyWith(
      time: parseTimeDisplay(timeDisplay),
      showSails: showSails,
    ),
  );
  // Storm-based warnings from the NWS API, drawn over the radar (`W`); a
  // replay's from IEM, at its time.
  final warnings = WarningLayer(
    WarningFeed(store: RustWarningStore(), iemOnly: event != null),
  );
  // The RPG's storm cells, tracks, hail, mesocyclones and TVSs: off until
  // `K` or the toolbar's storm menu shows them (four more watches).
  final storms = StormLayer();
  // The 3D view of the echo tops or the Level II reflectivity: off until
  // `D` or the toolbar's button (one more watch, or the newest volume).
  // A replay reads the event's own volumes, polled by its clock.
  final storm3d = event == null
      ? Storm3DLayer()
      : Storm3DLayer(
          level2: ReplayLevel2Api(),
          volumePoll: Storm3DLayer.replayVolumePoll(replaySpeed),
        );
  // The desktop app's own updates (Linux and Windows installs only): the
  // first check a minute in, then every 12 hours.
  final updates = UpdateController(
    bridge: const RustUpdateBridge(),
    prefs: AppPrefs(SharedPreferencesStore()),
    policy: UpdatePolicy.forPlatform(),
  );
  unawaited(updates.start());
  Perf.instant('startup', 'run_app');
  if (event != null) {
    // The event's first radar at the default product, with choices kept in
    // memory (the real ones stay as they were), no site status, and only
    // the event's radars on the national map.
    runApp(
      DarxenApp(
        config: config,
        warnings: warnings,
        storms: storms,
        storm3d: storm3d,
        prefs: AppPrefs(MemoryStore({'v1.site': event.sites.first})),
        siteLookup: SubsetSiteLookup(const FfiSiteLookup(), event.sites),
        updates: updates,
        hdPolicy: HdPolicy.forPlatform(),
      ),
    );
    return;
  }
  // The radars' own outage notices and operating state.
  final siteStatus = SiteStatusFeed(
    api: kIsWeb ? WebSiteStatusApi() : const NativeSiteStatusApi(),
  );
  runApp(
    DarxenApp(
      config: config,
      warnings: warnings,
      storms: storms,
      storm3d: storm3d,
      siteStatus: siteStatus,
      updates: updates,
      hdPolicy: HdPolicy.forPlatform(),
    ),
  );
}

/// The Android Auto display's entry point, run by the car session's own
/// Flutter engine (`DarxenCarAppService.kt`), which renders it to the
/// car's surface. The radar follows the driver: see [CarController].
@pragma('vm:entry-point')
Future<void> carMain() async {
  installErrorHandling();
  WidgetsFlutterBinding.ensureInitialized();
  await RustLib.init();
  // A replay's clock (the phone's engine set up the same mode in Rust).
  configureReplay();
  final config = ValueNotifier(carAnnotationConfig(defaultAnnotationConfig()));
  final car = CarController(
    startup: StartupController(
      prefs: AppPrefs(SharedPreferencesStore()),
      location: const GeolocatorLocationService(),
      directory: const FfiSiteDirectory(),
      hdPolicy: HdPolicy.car,
      // Highway speeds: the nearest radar changes faster than at home.
      refreshEvery: const Duration(minutes: 5),
    ),
  );
  runApp(CarRadarApp(controller: car, config: config));
  await car.start();
}

class DarxenApp extends StatefulWidget {
  const DarxenApp({
    super.key,
    required this.config,
    this.warnings,
    this.storms,
    this.storm3d,
    this.siteStatus,
    this.prefs,
    this.siteLookup,
    this.updates,
    this.hdPolicy = HdPolicy.none,
  });

  final ValueNotifier<AnnotationConfig> config;
  final WarningLayer? warnings;
  final StormLayer? storms;
  final Storm3DLayer? storm3d;
  final SiteStatusFeed? siteStatus;

  /// The remembered choices; shared preferences by default.
  final AppPrefs? prefs;

  /// The national map's sites; all of them by default.
  final SiteLookup? siteLookup;

  /// The desktop app's updates, for About and the "ready" notice; `null`
  /// for none.
  final UpdateController? updates;

  /// Where HD radar is offered ([HdPolicy.forPlatform] in the app).
  final HdPolicy hdPolicy;

  @override
  State<DarxenApp> createState() => _DarxenAppState();
}

class _DarxenAppState extends State<DarxenApp> {
  final _navigation = AppNavigation();

  @override
  void initState() {
    super.initState();
    _navigation.radar = _radar();
  }

  Widget _radar() => AppFrame(
    child: RadarHome(
      source: radarFile,
      config: widget.config,
      warnings: widget.warnings,
      storms: widget.storms,
      storm3d: widget.storm3d,
      siteStatus: widget.siteStatus,
      prefs: widget.prefs,
      siteLookup: widget.siteLookup,
      hdPolicy: widget.hdPolicy,
      navigation: _navigation,
    ),
  );

  @override
  void didUpdateWidget(DarxenApp oldWidget) {
    super.didUpdateWidget(oldWidget);
    _navigation.radar = _radar();
  }

  @override
  void dispose() {
    _navigation.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final updates = widget.updates;
    final app = ValueListenableBuilder(
      valueListenable: _navigation.title,
      builder: (context, title, _) => MaterialApp.router(
        // A browser's tab; elsewhere it names the app (Android's recents).
        title: kIsWeb ? title : 'Darxen',
        theme: darxenTheme,
        builder: updates == null
            ? null
            : (context, child) =>
                  UpdateNotices(controller: updates, child: child!),
        routeInformationProvider: _navigation.provider,
        routeInformationParser: const HistoryEntryParser(),
        routerDelegate: _navigation,
      ),
    );
    return updates == null ? app : UpdateScope(controller: updates, child: app);
  }
}

/// The phone app's theme: pages (About, the licenses) follow Android's
/// predictive back gesture, the page behind peeking out as it's dragged.
final darxenTheme = ThemeData(
  pageTransitionsTheme: PageTransitionsTheme(
    builders: {
      ...const PageTransitionsTheme().builders,
      TargetPlatform.android: const PredictiveBackPageTransitionsBuilder(),
    },
  ),
);

/// The app's window: a dark page drawn edge to edge, under the system's
/// status and navigation bars (Android 15+ always draws apps that way). The
/// bars are transparent with light icons; [child] lays out against
/// `MediaQuery.paddingOf`, so the toolbar and loop bar paint under them and
/// keep their controls clear ([SystemBarBackdrop]), and the map fills the
/// window.
class AppFrame extends StatelessWidget {
  const AppFrame({super.key, required this.child});

  static const background = Color(0xFF101418);

  final Widget child;

  @override
  Widget build(BuildContext context) {
    return AnnotatedRegion<SystemUiOverlayStyle>(
      value: SystemUiOverlayStyle.light.copyWith(
        statusBarColor: const Color(0x00000000),
        systemNavigationBarColor: const Color(0x00000000),
        systemNavigationBarIconBrightness: Brightness.light,
        // The bars sit over the toolbar and loop bar, dark already: no scrim.
        systemNavigationBarContrastEnforced: false,
        systemStatusBarContrastEnforced: false,
      ),
      child: Scaffold(backgroundColor: background, body: child),
    );
  }
}

/// The app's radar ([StartupController] decides what shows): [source]
/// when given (the `RADAR_FILE` override); otherwise the remembered radar,
/// or on first launch the national map with the welcome card. Then any
/// radar picked on the map, in the chooser (`/` or the toolbar's radar
/// chip), or by location.
class RadarHome extends StatefulWidget {
  const RadarHome({
    super.key,
    this.source = '',
    required this.config,
    this.open,
    this.uriForSite,
    this.catalog,
    this.prefs,
    this.location,
    this.directory,
    this.siteLookup,
    this.hdPolicy = HdPolicy.none,
    this.warnings,
    this.storms,
    this.storm3d,
    this.siteStatus,
    this.navigation,
  });

  /// Keeps the address in step, and says what it asked for; `null` for
  /// none (tests).
  final AppNavigation? navigation;

  /// Warning polygons over the radar; `null` for none (tests).
  final WarningLayer? warnings;

  /// Storm cells over the radar, following the shown site; `null` for
  /// none (tests).
  final StormLayer? storms;

  /// The 3D view's echo tops, following the shown site; `null` for none
  /// (tests).
  final Storm3DLayer? storm3d;

  /// The radars' notices and status, followed for the selected site;
  /// `null` for none (tests).
  final SiteStatusFeed? siteStatus;

  /// A `live://` URI, a Level III file or directory, or `mock://`; empty
  /// for the normal startup.
  final String source;
  final ValueNotifier<AnnotationConfig> config;

  /// Opens live sources (tests pass fakes).
  final LiveControllerFactory? open;
  final SiteUriBuilder? uriForSite;
  final ProductCatalog? catalog;

  /// The remembered choices (shared preferences by default).
  final AppPrefs? prefs;
  final LocationService? location;
  final SiteDirectory? directory;

  /// For the national map (the bridge by default).
  final SiteLookup? siteLookup;

  /// Where HD radar is offered; none by default (tests).
  final HdPolicy hdPolicy;

  @override
  State<RadarHome> createState() => RadarHomeState();
}

class RadarHomeState extends State<RadarHome> with WidgetsBindingObserver {
  late final StartupController startup = StartupController(
    prefs: widget.prefs ?? AppPrefs(SharedPreferencesStore()),
    location: widget.location ?? const GeolocatorLocationService(),
    directory: widget.directory ?? const FfiSiteDirectory(),
    sourceOverride: widget.source,
    open: widget.open,
    uriForSite: widget.uriForSite,
    catalog: widget.catalog,
    hdPolicy: widget.hdPolicy,
  );

  /// The national map's view, carried into the first radar's viewport.
  final _nationalView = TransformationController();
  MapViewHandoff? _handoff;
  bool _wasNational = false;

  /// The first radar was picked from a list (the chooser, or "Use my
  /// location"), not found on the map: its glide also zooms to fit it.
  bool _fitFirst = false;
  final _nationalKey = GlobalKey();

  /// The national map's size, read while it is still laid out.
  Size? get _nationalSize =>
      (_nationalKey.currentContext?.findRenderObject() as RenderBox?)?.size;

  /// The sources, once [StartupController.start] has created them.
  RadarSourceController? get sources => startup.sources;

  /// Whether the toolbar has the HD chip and `H` toggles it.
  bool get _hdControl =>
      widget.hdPolicy.available && widget.hdPolicy.hasControl;

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addObserver(this);
    startup.addListener(_followSources);
    if (widget.siteStatus != null)
      _statusHold = Timer(_statusHoldFor, _startStatus);
    startup.start(opening: widget.navigation?.opening ?? AppLocation.national);
    widget.navigation?.attach(startup);
  }

  /// The radar's own requests go first: its status and the outage notices
  /// wait until it is on screen, at most this long.
  static const _statusHoldFor = Duration(seconds: 5);
  Timer? _statusHold;

  void _startStatus() {
    _statusHold?.cancel();
    _statusHold = null;
    widget.siteStatus?.start();
  }

  /// Ends the hold once a radar is shown, or the national map is (whose
  /// pips carry the notices, and which has no radar to wait for).
  void _checkStatusHold() {
    if (_statusHold == null) return;
    final sources = startup.sources;
    final shown =
        sources != null &&
        !sources.radarCleared &&
        (sources.active?.frames.isNotEmpty ?? false);
    if (shown || startup.showWelcome) _startStatus();
  }

  RadarSourceController? _followed;

  /// Follows the sources once startup creates them, so the status feed
  /// knows the selected site.
  void _followSources() {
    _checkStatusHold();
    final problem = startup.takeLinkProblem();
    if (problem != null) _say(problem);
    final sources = startup.sources;
    if (identical(sources, _followed)) return;
    // The preferences are read by the time the sources exist.
    final storm3d = widget.storm3d;
    if (sources != null && _followed == null && storm3d != null) {
      storm3d
        ..restoreMode(startup.prefs.storm3dMode)
        ..restoreExaggeration(startup.prefs.storm3dHeight)
        ..onMode = ((mode) =>
            unawaited(startup.prefs.setStorm3dMode(mode.name)))
        ..onExaggeration = ((times) =>
            unawaited(startup.prefs.setStorm3dHeight(times)));
    }
    _followed?.removeListener(_onSelectedSite);
    _followed = sources?..addListener(_onSelectedSite);
    sources?.setForeground(_foreground);
    _onSelectedSite();
  }

  bool _foreground = true;

  /// Warnings, site status, the radar and storms are polled only while the
  /// app is visible (an unfocused desktop window is `inactive`, and still
  /// shown). Back in view, each catches up.
  void _setForeground(bool foreground) {
    _foreground = foreground;
    widget.warnings?.feed.setForeground(foreground);
    widget.siteStatus?.setForeground(foreground);
    _followed?.setForeground(foreground);
    widget.storms?.setForeground(foreground);
    widget.storm3d?.setForeground(foreground);
  }

  void _onSelectedSite() {
    _checkStatusHold();
    final sources = _followed;
    widget.siteStatus?.select(sources?.selectedSite);
    widget.storms?.follow(
      site: sources?.activeSite,
      tdwr: sources?.selectedIsTdwr ?? false,
      frameCount: sources?.active?.frameCount ?? 12,
    );
    widget.storm3d?.follow(
      site: sources?.activeSite,
      tdwr: sources?.selectedIsTdwr ?? false,
      frameCount: sources?.active?.frameCount ?? 12,
    );
  }

  @override
  void didChangeAppLifecycleState(AppLifecycleState state) {
    if (state == AppLifecycleState.resumed) startup.onResumed();
    switch (state) {
      case AppLifecycleState.resumed:
        _setForeground(true);
      case AppLifecycleState.hidden ||
          AppLifecycleState.paused ||
          AppLifecycleState.detached:
        _setForeground(false);
      case AppLifecycleState.inactive:
        break;
    }
  }

  @override
  void dispose() {
    WidgetsBinding.instance.removeObserver(this);
    _statusHold?.cancel();
    widget.navigation?.detach();
    startup.removeListener(_followSources);
    _followed?.removeListener(_onSelectedSite);
    startup.dispose();
    _nationalView.dispose();
    super.dispose();
  }

  Future<void> openChooser() async {
    final fix = startup.fix.value;
    final icao = await showRadarChooser(
      context,
      directory: startup.directory,
      recentSites: startup.prefs.recentSites,
      near: fix == null ? null : GeoPoint(latDeg: fix.lat, lonDeg: fix.lon),
      dismissible: !startup.showWelcome,
    );
    if (icao == null || !mounted) return;
    _fitFirst = _wasNational;
    startup.chooseSite(icao);
  }

  Future<void> _useMyLocation() async {
    _fitFirst = true;
    final result = await startup.useMyLocation();
    // No fix: a pip clicked later keeps the map's zoom.
    if (startup.showWelcome) _fitFirst = false;
    _explain(result, welcome: true);
  }

  /// The "My location" button and `G`.
  Future<void> _locateMe() async {
    if (startup.showWelcome && startup.fix.value == null)
      return _useMyLocation();
    _explain(await startup.locateMe());
  }

  void _say(String message) {
    if (!mounted) return;
    ScaffoldMessenger.maybeOf(context)
      ?..hideCurrentSnackBar()
      ..showSnackBar(
        SnackBar(key: const Key('linkProblem'), content: Text(message)),
      );
  }

  /// Says why there is no location, when only the user can change that.
  /// (The welcome card shows its own message for a missing fix.)
  void _explain(LocateResult result, {bool welcome = false}) {
    final message = locationMessage(result, web: kIsWeb, welcome: welcome);
    if (message == null || !mounted) return;
    ScaffoldMessenger.maybeOf(context)
      ?..hideCurrentSnackBar()
      ..showSnackBar(
        SnackBar(
          key: const Key('locationMessage'),
          content: Text(message.text),
          action: switch (message.settings) {
            null => null,
            final page => SnackBarAction(
              label: 'Settings',
              onPressed: () => unawaited(
                startup.openSettings(app: page == SettingsPage.app),
              ),
            ),
          },
        ),
      );
  }

  /// `/` opens the chooser and `G` centres the location, wherever the
  /// focus is below.
  Widget _keys(Widget child) => Focus(
    canRequestFocus: false,
    skipTraversal: true,
    onKeyEvent: (node, event) {
      if (event is! KeyDownEvent || isChordPressed)
        return KeyEventResult.ignored;
      if (event.logicalKey == LogicalKeyboardKey.slash) {
        openChooser();
        return KeyEventResult.handled;
      }
      if (event.logicalKey == LogicalKeyboardKey.keyG) {
        unawaited(_locateMe());
        return KeyEventResult.handled;
      }
      return KeyEventResult.ignored;
    },
    child: child,
  );

  @override
  Widget build(BuildContext context) {
    final warnings = widget.warnings;
    final storms = widget.storms;
    final siteStatus = widget.siteStatus;
    var home = _myLocation(_home(context));
    if (siteStatus != null)
      home = SiteStatusScope(feed: siteStatus, child: home);
    if (storms != null) home = StormScope(layer: storms, child: home);
    final storm3d = widget.storm3d;
    if (storm3d != null) home = Storm3DScope(layer: storm3d, child: home);
    return warnings == null ? home : WarningScope(layer: warnings, child: home);
  }

  /// The map's "My location" button, where location can be had (not for a
  /// `RADAR_FILE` override).
  Widget _myLocation(Widget home) => ListenableBuilder(
    listenable: startup,
    builder: (context, child) =>
        startup.locationAvailable &&
            !(startup.sourceOverride?.isNotEmpty ?? false)
        ? MyLocationScope(
            on: startup.locationOn,
            locating: startup.locating,
            onPressed: _locateMe,
            child: child!,
          )
        : child!,
    child: home,
  );

  Widget _home(BuildContext context) {
    return ListenableBuilder(
      listenable: startup,
      builder: (context, _) {
        final sources = startup.sources;
        if (sources == null) return const SizedBox.expand();
        final live = startup.sourceOverride?.isNotEmpty ?? false;
        final chooser = live ? null : openChooser;
        return LocationScope(
          location: startup.fix,
          recenter: startup.recenterRequests,
          child: SitePickerScope(
            picker: sources,
            child: ListenableBuilder(
              listenable: sources,
              builder: (context, _) {
                final active = sources.active;
                if (active != null) {
                  if (_wasNational) {
                    // The first radar from the national map: start from its view.
                    _wasNational = false;
                    _handoff = NationalMapView.handoffFrom(
                      _nationalView,
                      size: _nationalSize,
                      fit: _fitFirst,
                    );
                    _fitFirst = false;
                  }
                  final suggestion = startup.suggestion;
                  final switched = startup.autoSwitched;
                  // One viewport across site and product switches: its view,
                  // and the old picture until the new one is ready, carry over.
                  return _keys(
                    ProductShortcuts(
                      controller: sources,
                      hdControl: _hdControl,
                      child: ToolbarLayout(
                        toolbar: ProductToolbar(
                          controller: sources,
                          onChooseRadar: chooser,
                          hdControl: _hdControl,
                        ),
                        banner: suggestion == null
                            ? null
                            : SiteSwitchBanner(
                                icao: suggestion.icao,
                                km: suggestion.km,
                                onSwitch: startup.acceptSuggestion,
                                onDismiss: startup.dismissSuggestion,
                              ),
                        body: Stack(
                          fit: StackFit.expand,
                          children: [
                            MapViewHandoffScope(
                              handoff: _handoff,
                              child: LiveRadarViewport(
                                key: const ValueKey('live'),
                                controller: active,
                                config: widget.config,
                                sourceController: sources,
                              ),
                            ),
                            if (switched != null)
                              Positioned(
                                left: 0,
                                right: 0,
                                bottom:
                                    kLoopBarHeight +
                                    16 +
                                    MediaQuery.paddingOf(context).bottom,
                                child: Center(
                                  child: AutoSwitchToast(
                                    key: ValueKey('toast-${switched.to}'),
                                    icao: switched.to,
                                    onUndo: startup.undoAutoSwitch,
                                    onTimeout: startup.dismissAutoSwitch,
                                  ),
                                ),
                              ),
                          ],
                        ),
                      ),
                    ),
                  );
                }
                final path = sources.filePath;
                if (path != null) {
                  // No toolbar to take the status bar: the overlay corners
                  // keep clear of it themselves ([InfoInsets.of]).
                  return FileRadarHome(
                    path: path,
                    config: widget.config,
                    status: (child) =>
                        SwitchStatusLine(controller: sources, child: child),
                  );
                }
                if (startup.phase == StartupPhase.national) {
                  _wasNational = true;
                  return _keys(
                    ProductShortcuts(
                      controller: sources,
                      hdControl: _hdControl,
                      child: Focus(
                        autofocus: true,
                        child: ToolbarLayout(
                          toolbar: ProductToolbar(
                            controller: sources,
                            onChooseRadar: chooser,
                            hdControl: _hdControl,
                          ),
                          body: NationalMapView(
                            key: _nationalKey,
                            controller: _nationalView,
                            siteLookup:
                                widget.siteLookup ?? const FfiSiteLookup(),
                            children: [
                              if (startup.showWelcome)
                                SafeArea(
                                  top: false,
                                  child: WelcomeCard(
                                    locationAvailable:
                                        startup.locationAvailable,
                                    locating: startup.locating,
                                    message: startup.welcomeMessage,
                                    onUseLocation: _useMyLocation,
                                    onChoose: openChooser,
                                  ),
                                ),
                              Positioned(
                                right:
                                    kInfoMargin +
                                    MediaQuery.paddingOf(context).right,
                                bottom:
                                    kInfoMargin +
                                    MediaQuery.paddingOf(context).bottom,
                                child: SwitchStatusLine(
                                  controller: sources,
                                  child: const SizedBox.shrink(),
                                ),
                              ),
                            ],
                          ),
                        ),
                      ),
                    ),
                  );
                }
                final uri = sources.activeUri ?? '';
                return SafeArea(
                  child: Center(
                    child: FrameErrorLine(
                      error: FrameError(
                        message: frameErrorMessage(
                          kind: LiveErrorKind.invalid,
                          offline: false,
                          hasFrames: false,
                          name: liveSourceLabel(uri),
                        )!,
                        detail: '${sources.error}',
                        kind: LiveErrorKind.invalid,
                        uri: uri,
                      ),
                    ),
                  ),
                );
              },
            ),
          ),
        );
      },
    );
  }
}

/// A file, or a directory played as a loop: asks Rust to list [path] as a
/// directory first, and shows it as a single file if that fails.
class FileRadarHome extends StatefulWidget {
  const FileRadarHome({
    super.key,
    required this.path,
    required this.config,
    this.status,
  });

  final String path;
  final ValueNotifier<AnnotationConfig> config;

  /// Wraps the bottom-right block (the site-switch status line).
  final Widget Function(Widget child)? status;

  @override
  State<FileRadarHome> createState() => _FileRadarHomeState();
}

class _FileRadarHomeState extends State<FileRadarHome> {
  StaticLoopSource? _loop;
  bool _resolved = false;
  String? _error;

  int _generation = 0;

  @override
  void initState() {
    super.initState();
    _resolve();
  }

  @override
  void didUpdateWidget(FileRadarHome oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.path != widget.path) {
      _loop?.dispose();
      _loop = null;
      _resolved = false;
      _error = null;
      _resolve();
    }
  }

  void _resolve() {
    final generation = ++_generation;
    final path = widget.path;
    if (path.startsWith('mock://')) {
      _resolved = true;
      return;
    }
    bool stale() => !mounted || generation != _generation;
    listRadarFrames(dir: path).then(
      (dir) {
        if (stale()) return;
        setState(() {
          _resolved = true;
          if (dir.frames.isEmpty) {
            _error = '$path: no Level III files';
          } else {
            _loop = StaticLoopSource(dir.frames);
          }
        });
      },
      // Not a directory: a single file.
      onError: (Object _) {
        if (!stale()) setState(() => _resolved = true);
      },
    );
  }

  @override
  void dispose() {
    _loop?.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final loop = _loop;
    final error = _error;
    if (!_resolved) return const SizedBox.expand();
    if (error != null) {
      return Center(
        child: Text(error, style: const TextStyle(color: Color(0xFFFF6E6E))),
      );
    }
    final status = widget.status ?? (child) => child;
    if (loop != null) {
      return RadarLoopView(
        source: loop,
        config: widget.config,
        bottomRight: (player) => status(LoopStatusLine(player: player)),
      );
    }
    return RadarInfoShortcuts(
      config: widget.config,
      child: AnnotatedRadarViewport(
        filePath: widget.path,
        config: widget.config,
        bottomRight: status(const SizedBox.shrink()),
      ),
    );
  }
}
