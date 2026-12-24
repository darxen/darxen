import 'package:flutter/foundation.dart';
import 'package:material_ui/material_ui.dart';

import '../widgets/about_page.dart';
import '../widgets/radar_source_controller.dart';
import 'app_location.dart';
import 'browser_address.dart';
import 'startup_controller.dart';

/// One entry of the browser's history: where it is, and how Back leaves it.
///
/// Entries are numbered as the browser has them. Some outlive what they were
/// made for: a sheet closed by a tap leaves its entry on top. Such an entry
/// is [spent]: it stands for the entry [at] below it, whose content it shows.
class HistoryEntry {
  HistoryEntry(
    this.location, {
    required this.index,
    int? at,
    int? back,
    this.sheet = false,
  }) : at = at ?? index,
       back = back ?? index - 1;

  /// Reads what [toRoute] wrote; an entry of someone else's making (a typed
  /// address) gets [index].
  factory HistoryEntry.of(RouteInformation route, {required int index}) {
    final location = AppLocation.parse(route.uri);
    final state = route.state;
    if (state is! Map) return HistoryEntry(location, index: index);
    // Numbers come back from JavaScript as doubles.
    int? number(String key) => switch (state[key]) {
      final num n => n.toInt(),
      _ => null,
    };
    return HistoryEntry(
      location,
      index: number('index') ?? index,
      at: number('at'),
      back: number('back'),
      sheet: state['sheet'] == true,
    );
  }

  /// What it shows. Changes in place, as with the product.
  AppLocation location;

  /// Its place in the browser's history, from 0 where the app opened.
  final int index;

  /// The entry this stands for: itself, unless [spent].
  final int at;

  /// Where Back goes: below 0, out of the app.
  final int back;

  /// Made for a sheet or dialog over the page.
  final bool sheet;

  bool get spent => at != index;

  RouteInformation toRoute() => RouteInformation(
    uri: location.toUri(),
    state: {'index': index, 'at': at, 'back': back, 'sheet': sheet},
  );
}

class HistoryEntryParser extends RouteInformationParser<RouteInformation> {
  const HistoryEntryParser();

  @override
  Future<RouteInformation> parseRouteInformation(RouteInformation route) =>
      SynchronousFuture(route);
}

/// Shows [navigation]'s pages, and keeps the browser's address and history
/// in step with the app.
///
/// [RadarSourceController] stays the one source of what is shown: this
/// listens to it to write the address, and asks [StartupController] for
/// another radar when Back or Forward changes the address.
///
/// * **New entries:** the user picking another radar, About, the licenses,
///   and a sheet or dialog opening. Only ever in answer to a click or key:
///   Firefox's Back skips entries made without one.
/// * **Replaced in place:** the product and tilt, and what the app does by
///   itself.
/// * **Closed other than by Back** (a sheet tapped away, About's arrow): the
///   entry stays on top, [HistoryEntry.spent]. The next new entry replaces
///   it, and Back steps past the one it stands for. Going back at once
///   instead would race with whatever opens next: `history.back()` is
///   asynchronous.
///
/// The Router isn't asked to report addresses ([currentConfiguration] stays
/// `null`), since it can't tell these cases apart.
class AppNavigation extends RouterDelegate<RouteInformation>
    with ChangeNotifier, PopNavigatorRouterDelegateMixin<RouteInformation> {
  AppNavigation({
    RouteInformationProvider? provider,
    this.go = historyGo,
    this.radar = const SizedBox.shrink(),
  }) : provider =
           provider ??
           PlatformRouteInformationProvider(
             initialRouteInformation: RouteInformation(
               uri:
                   Uri.tryParse(
                     WidgetsBinding
                         .instance
                         .platformDispatcher
                         .defaultRouteName,
                   ) ??
                   Uri(path: '/'),
               state: initialHistoryState(),
             ),
           ) {
    var entry = HistoryEntry.of(this.provider.value, index: 0);
    // A reload doesn't bring a sheet back.
    if (entry.sheet) entry = _spend(entry);
    _remember(entry);
    _page = entry.location.page;
  }

  final RouteInformationProvider provider;

  /// Moves through the browser's history.
  final void Function(int delta) go;

  /// The first page.
  Widget radar;

  @override
  final GlobalKey<NavigatorState> navigatorKey = GlobalKey<NavigatorState>();
  late final _observer = _SheetObserver(this);

  /// The entries made or visited since the page loaded, by index. They are
  /// ahead of the browser's own copy where something changed in an entry
  /// that wasn't the current one.
  final _entries = <int, HistoryEntry>{};
  late HistoryEntry _current;
  late AppPage _page;

  /// The open sheets and dialogs, by their entry's index, lowest first.
  final _sheets = <(int, Route<dynamic>)>[];

  /// Open popup menus, which have no entry.
  final _menus = <Route<dynamic>>[];

  StartupController? _startup;
  RadarSourceController? _sources;

  /// What the radar page shows, as last written; `null` until it is known.
  AppLocation? _shown;

  /// An address to open once the preferences have been read.
  AppLocation? _deferred;
  bool _opening = false;

  /// The page's title, for tabs, bookmarks and the history menu.
  final title = ValueNotifier('Darxen');

  static AppNavigation? maybeOf(BuildContext context) {
    final delegate = Router.maybeOf<Object?>(context)?.routerDelegate;
    return delegate is AppNavigation ? delegate : null;
  }

  /// What the address asked for at launch.
  AppLocation get opening => _current.location;

  /// The radar page's address, for Copy link; `null` before it is known and
  /// for a `RADAR_FILE` override, which has none.
  AppLocation? get link => _shown;

  // -- The radar ------------------------------------------------------------

  /// Follows what [startup] shows.
  void attach(StartupController startup) {
    _startup = startup..addListener(_sync);
    _sync();
  }

  void detach() {
    _startup?.removeListener(_sync);
    _sources?.removeListener(_sync);
    _startup = _sources = null;
  }

  /// The radar page's address, from the sources.
  AppLocation _locate(RadarSourceController sources) {
    final site = sources.selectedSite;
    if (site == null) return AppLocation.national;
    final p = sources.selectedProduct;
    if (p != null && p.site == site) {
      final product = sources.standardName(p);
      if (product != null) return AppLocation.radar(site, product);
    }
    // Not a catalogue product.
    return AppLocation.radar(
      site,
      site == sources.activeSite ? sources.activeProduct : null,
    );
  }

  /// The sources, listened to: the national map has its own. `null` until
  /// the preferences are read, and for a `RADAR_FILE` override.
  RadarSourceController? _follow() {
    final startup = _startup;
    if (startup?.sourceOverride?.isNotEmpty ?? false) return null;
    final sources = startup?.sources;
    if (!identical(sources, _sources)) {
      _sources?.removeListener(_sync);
      _sources = sources?..addListener(_sync);
    }
    return sources;
  }

  void _sync() {
    if (_opening || _follow() == null) return;
    final deferred = _deferred;
    if (deferred != null) {
      _deferred = null;
      _open(deferred);
    }
    final now = _locate(_follow()!);
    final before = _shown;
    if (now != before) {
      _shown = now;
      final picked =
          before != null &&
          deferred == null &&
          now.site != before.site &&
          !_startup!.switchingByItself;
      if (picked) {
        _add(now);
      } else {
        _correct(now);
        // Always written the first time, so the entry has a state.
        _report(_current, add: false);
      }
    }
    _updateTitle();
  }

  /// Puts [shown] in the current entry and those below it for the same
  /// radar page: under a sheet, a spent entry, or About.
  void _correct(AppLocation shown) {
    HistoryEntry? entry = _current;
    while (entry != null) {
      final radar = entry.location.page == AppPage.radar;
      if (radar) entry.location = shown;
      if (radar && !entry.sheet && !entry.spent) return;
      entry = _entries[entry.spent ? entry.at : entry.back];
    }
  }

  void _open(AppLocation location) {
    if (location.page != AppPage.radar) return;
    final startup = _startup;
    if (startup == null) return;
    if (startup.sources == null) {
      _deferred = location;
      return;
    }
    _opening = true;
    try {
      startup.openLocation(location);
    } finally {
      _opening = false;
    }
  }

  void _updateTitle() {
    final sources = _sources;
    final site = _shown?.site;
    final p = sources?.selectedProduct;
    title.value = switch (_page) {
      AppPage.about => 'About · Darxen',
      AppPage.licenses => 'Licenses · Darxen',
      AppPage.radar when site == null => 'Darxen',
      // `~0.5°` until a frame says; near enough for a title.
      AppPage.radar when p != null && p.site == site =>
        '$site ${sources!.productLabel(p).replaceAll('~', '')} · Darxen',
      AppPage.radar => '$site · Darxen',
    };
  }

  // -- Pages and sheets -----------------------------------------------------

  void openAbout() => _openPage(AppLocation.about);

  void openLicenses() => _openPage(AppLocation.licenses);

  void _openPage(AppLocation location) {
    if (location.page == _page) return;
    _page = location.page;
    _add(location);
    _updateTitle();
    notifyListeners();
  }

  /// A page went: closed by its arrow, a gesture or the system's Back.
  void _onPageGone(Page<Object?> page) {
    final gone = page.key;
    if (gone is! ValueKey<AppPage> || gone.value.index > _page.index) return;
    if (gone.value == AppPage.radar) return;
    _page = AppPage.values[gone.value.index - 1];
    _closed();
    _updateTitle();
    notifyListeners();
  }

  void _onOpened(Route<dynamic> route) {
    if (route is ModalBottomSheetRoute || route is RawDialogRoute) {
      _add(_current.location, sheet: true);
      _sheets.add((_current.index, route));
    } else if (route is PopupRoute) {
      _menus.add(route);
    }
  }

  void _onGone(Route<dynamic> route) {
    _menus.remove(route);
    final at = _sheets.indexWhere((s) => s.$2 == route);
    if (at < 0) return; // closed by Back
    _sheets.removeAt(at);
    _closed();
  }

  // -- History --------------------------------------------------------------

  void _remember(HistoryEntry entry) {
    _entries[entry.index] = entry;
    _current = entry;
  }

  void _report(HistoryEntry entry, {required bool add}) =>
      provider.routerReportsNewRouteInformation(
        entry.toRoute(),
        type: add
            ? RouteInformationReportingType.navigate
            : RouteInformationReportingType.neglect,
      );

  /// A new entry, in place of a spent one.
  void _add(AppLocation location, {bool sheet = false}) {
    final under = _current;
    final index = under.spent ? under.index : under.index + 1;
    if (!under.spent) _entries.removeWhere((i, _) => i >= index);
    _remember(
      HistoryEntry(location, index: index, back: under.at, sheet: sheet),
    );
    _report(_current, add: !under.spent);
  }

  /// What the current entry was made for closed without Back.
  void _closed() {
    _remember(_spend(_current));
    _report(_current, add: false);
  }

  /// [entry], showing what is under it instead.
  HistoryEntry _spend(HistoryEntry entry) {
    final under = _entries[entry.back];
    final location =
        under?.location ??
        (entry.location.page == AppPage.licenses
            ? AppLocation.about
            : entry.sheet
            ? entry.location
            : _shown ?? AppLocation.national);
    // Nothing of the app's is below: it becomes that page.
    if (entry.back < 0) return HistoryEntry(location, index: entry.index);
    return HistoryEntry(
      location,
      index: entry.index,
      at: under?.at ?? entry.back,
      back: under?.back ?? entry.back - 1,
    );
  }

  @override
  Future<void> setInitialRoutePath(RouteInformation configuration) =>
      SynchronousFuture(null); // the constructor read it

  /// Back or Forward, or a link that Android gives the running app.
  @override
  Future<void> setNewRoutePath(RouteInformation configuration) {
    _arrive(configuration);
    return SynchronousFuture(null);
  }

  void _arrive(RouteInformation route) {
    final from = _current;
    final browsers = HistoryEntry.of(route, index: from.index + 1);
    // A link: a new entry over whatever is open.
    final link = route.state is! Map;
    var entry = link ? browsers : _entries[browsers.index] ?? browsers;
    if (entry.index == from.index && entry.location == from.location) return;
    final navigator = navigatorKey.currentState;
    // An open menu closes, whatever else Back does.
    for (final menu in _menus.toList().reversed) {
      if (menu.isCurrent) navigator?.pop();
    }
    _menus.clear();
    if (entry.index == from.index - 1 && entry.index > from.back) {
      // What this entry shows is already on screen: on to the next. If
      // there is none (the app opened in this tab), it stays here, so it
      // has to say what is shown.
      if (entry.index != from.at) {
        entry = HistoryEntry(
          from.location,
          index: entry.index,
          at: from.at,
          back: from.back,
        );
        _report(entry, add: false);
      }
      _remember(entry);
      go(from.back - entry.index);
      return;
    }
    // Off the list first, so that closing them doesn't count as a tap.
    final closing = [
      for (final (index, sheet) in _sheets)
        if (link || index > entry.index) sheet,
    ];
    _sheets.removeWhere((s) => link || s.$1 > entry.index);
    for (final sheet in closing.reversed) {
      if (sheet.isCurrent) {
        navigator?.pop();
      } else if (sheet.isActive) {
        navigator?.removeRoute(sheet);
      }
    }
    // Forward onto a sheet's entry: the page, without the sheet.
    if (entry.sheet && !_sheets.any((s) => s.$1 == entry.index))
      entry = _spend(entry);
    _remember(entry);
    final page = entry.location.page;
    if (page == AppPage.radar) {
      // A link to `/` only asks for the app, at whatever radar it shows.
      final any = link && entry.location == AppLocation.national;
      if (!any && entry.location != _shown) _open(entry.location);
      final sources = _follow();
      // Corrected, if it asked for something there isn't.
      if (_deferred == null && sources != null)
        _correct(_shown = _locate(sources));
    }
    if (entry.location.toUri() != route.uri ||
        entry.sheet != browsers.sheet ||
        entry.at != browsers.at ||
        link)
      _report(entry, add: false);
    final changed = page != _page;
    _page = page;
    _updateTitle();
    if (changed) notifyListeners();
  }

  // -- The Navigator --------------------------------------------------------

  @override
  Widget build(BuildContext context) => Navigator(
    key: navigatorKey,
    observers: [_observer],
    onDidRemovePage: _onPageGone,
    pages: [
      MaterialPage<void>(key: const ValueKey(AppPage.radar), child: radar),
      if (_page != AppPage.radar)
        const MaterialPage<void>(
          key: ValueKey(AppPage.about),
          child: AboutPage(),
        ),
      if (_page == AppPage.licenses)
        const MaterialPage<void>(
          key: ValueKey(AppPage.licenses),
          child: LicensesPage(),
        ),
    ],
  );

  @override
  void dispose() {
    detach();
    title.dispose();
    super.dispose();
  }
}

/// Tells [AppNavigation] of the sheets, dialogs and menus over its pages.
class _SheetObserver extends NavigatorObserver {
  _SheetObserver(this.navigation);

  final AppNavigation navigation;

  @override
  void didPush(Route<dynamic> route, Route<dynamic>? previousRoute) =>
      navigation._onOpened(route);

  @override
  void didPop(Route<dynamic> route, Route<dynamic>? previousRoute) =>
      navigation._onGone(route);

  @override
  void didRemove(Route<dynamic> route, Route<dynamic>? previousRoute) =>
      navigation._onGone(route);
}
