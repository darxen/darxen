import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart'
    show PlatformInt64Util;
import 'package:http/http.dart' as http;

import 'perf.dart';

import '../widgets/site_layer.dart' show SiteNotices;
import 'clock.dart';
import 'rust/api/status.dart' as rust;
import 'rust/api/web_live.dart' as web_live;
import 'web_live_watch.dart' show defaultHttpsBase;

export 'rust/api/status.dart'
    show FreeTextDto, GeneralStatusDto, OutageDto, SiteStatusDto;

/// A notice issued within this long is recent: it shows in the tooltip, and
/// in the status line while the radar has no recent scans.
const noticeRecentSeconds = 24 * 3600;

/// Where the feed gets status: Rust's fetcher on native, the browser on the
/// web, a fake in tests.
abstract interface class SiteStatusApi {
  /// Every site with notices, and when its newest was written (epoch).
  Future<Map<String, int>> outageIndex();

  /// [site]'s newest notice and operating state.
  Future<rust.SiteStatusDto> siteStatus(String site);
}

/// [SiteStatusApi] through `api::status` (HTTPS with the FTP fallback).
class NativeSiteStatusApi implements SiteStatusApi {
  const NativeSiteStatusApi();

  @override
  Future<Map<String, int>> outageIndex() async => {
    for (final o in await rust.fetchOutageIndex()) o.site: o.mtimeEpoch.toInt(),
  };

  @override
  Future<rust.SiteStatusDto> siteStatus(String site) =>
      rust.fetchSiteStatus(site: site);
}

/// [SiteStatusApi] for the browser: the files through `/tgftp`, parsed by
/// the `api::status` helpers, as `WebLiveWatch` reads radar rings.
class WebSiteStatusApi implements SiteStatusApi {
  WebSiteStatusApi({http.Client? client, String? base})
    : _client = client ?? Perf.httpClient(),
      _base = base ?? defaultHttpsBase();

  final http.Client _client;
  final String _base;

  static const _timeout = Duration(seconds: 20);

  Uri _url(String path) {
    final url = '$_base$path';
    return url.startsWith('/') ? Uri.base.resolve(url) : Uri.parse(url);
  }

  Future<http.Response> _get(String path) async {
    final response = await _client.get(_url(path)).timeout(_timeout);
    if (response.statusCode != 200)
      throw StateError('GET $path: HTTP ${response.statusCode}');
    return response;
  }

  @override
  Future<Map<String, int>> outageIndex() async {
    final html = (await _get(rust.outageIndexDir())).body;
    return {
      for (final o in rust.parseOutageIndex(html: html))
        o.site: o.mtimeEpoch.toInt(),
    };
  }

  @override
  Future<rust.SiteStatusDto> siteStatus(String site) async {
    final dirs = rust.siteStatusDirs(site: site);
    String file(String dir, int seq, int mtime) =>
        '${dir}sn.${seq.toString().padLeft(4, '0')}?m=$mtime';
    Future<rust.FreeTextDto?> ftm() async {
      final slot = rust.newestFtmSlot(html: (await _get(dirs.ftmDir)).body);
      if (slot == null) return null;
      final mtime = slot.mtimeEpoch.toInt();
      final bytes = (await _get(file(dirs.ftmDir, slot.seq, mtime))).bodyBytes;
      return rust.parseFtmDto(
        site: site,
        bytes: bytes,
        listedEpoch: PlatformInt64Util.from(mtime),
      );
    }

    Future<rust.GeneralStatusDto?> gsm() async {
      final slots = web_live.parseRingIndexHtml(
        html: (await _get(dirs.gsmDir)).body,
      );
      if (slots.isEmpty) return null;
      final bytes = (await _get(
        file(dirs.gsmDir, slots.first.seq, slots.first.mtimeEpoch.toInt()),
      )).bodyBytes;
      return rust.parseGsmDto(site: site, bytes: bytes);
    }

    final (notice, state) = (_attempt(ftm()), _attempt(gsm()));
    final (n, s) = (await notice, await state);
    if (n.error != null && s.error != null) throw n.error!;
    return rust.combineSiteStatus(site: site, ftm: n.value, gsm: s.value);
  }

  static Future<({T? value, Object? error})> _attempt<T>(
    Future<T?> future,
  ) async {
    try {
      return (value: await future, error: null);
    } catch (e) {
      return (value: null, error: e);
    }
  }
}

/// Which sites have sent a notice when (the outage index), and the status
/// of the sites asked about.
///
/// * Nothing is fetched for the selected site before [start], which the app
///   calls once the radar is on screen, or is taking its time.
/// * The index is fetched by [start], then every [interval] while the app
///   is in the foreground.
/// * The selected site's status is fetched when it is selected
///   ([select]), when its radar goes quiet ([quiet]), and every [interval].
/// * A hovered site's is fetched on demand ([ensure]) when its pip has a
///   badge.
///
/// A site's status is not fetched again within [minRefetch] unless the
/// listing could have changed (the next [interval] tick).
class SiteStatusFeed extends ChangeNotifier implements SiteNotices {
  SiteStatusFeed({
    required this.api,
    this.interval = const Duration(minutes: 15),
    this.minRefetch = const Duration(minutes: 1),
  });

  final SiteStatusApi api;
  final Duration interval;
  final Duration minRefetch;

  final _statuses = ValueNotifier<Map<String, rust.SiteStatusDto>>(const {});
  final _outages = ValueNotifier<Map<String, int>>(const {});

  /// Each fetched site's status, by ICAO.
  ValueListenable<Map<String, rust.SiteStatusDto>> get statuses => _statuses;

  /// Each site's newest notice time (epoch), from the outage index.
  ValueListenable<Map<String, int>> get outages => _outages;

  String? _selected;
  Timer? _timer;
  bool _foreground = true;
  bool _started = false;
  bool _disposed = false;
  final _fetchedAt = <String, DateTime>{};
  final _inFlight = <String, Future<void>>{};

  /// The site whose status the feed keeps fresh.
  String? get selected => _selected;

  /// Whether the periodic timer runs.
  @visibleForTesting
  bool get polling => _timer != null;

  /// Fetches the index and the selected site's status now, and starts the
  /// periodic refresh. Does nothing the second time.
  void start() {
    if (_started || _disposed) return;
    _started = true;
    unawaited(refreshIndex());
    final site = _selected;
    if (site != null) unawaited(fetch(site));
    _schedule();
  }

  void _schedule() {
    _timer?.cancel();
    _timer = _started && _foreground && !_disposed
        ? Timer.periodic(interval, (_) => _tick())
        : null;
  }

  void _tick() {
    unawaited(refreshIndex());
    final site = _selected;
    if (site != null) unawaited(fetch(site, force: true));
  }

  /// Pauses the refresh in the background; refreshes at once on return.
  void setForeground(bool foreground) {
    if (foreground == _foreground) return;
    _foreground = foreground;
    _schedule();
    if (foreground && _started) _tick();
  }

  /// Follows [site] (upper case), fetching its status now, or on [start].
  void select(String? site) {
    site = site?.toUpperCase();
    if (site == _selected) return;
    _selected = site;
    if (site != null && _started) unawaited(fetch(site));
  }

  String? _quietSite;

  /// The site whose radar is quiet (no recent scans, or a switch to it
  /// failed), as the status line last saw it.
  String? get quietSite => _quietSite;

  /// [site]'s radar went quiet (a notice may explain it: fetched now), or,
  /// for `null`, none is.
  void quiet(String? site) {
    site = site?.toUpperCase();
    if (site == _quietSite) return;
    _quietSite = site;
    if (site != null) unawaited(fetch(site));
    notifyListeners();
  }

  /// Fetches [site]'s status unless it was fetched within the last
  /// [interval]: for hovering a badged pip.
  void ensure(String site) {
    site = site.toUpperCase();
    final at = _fetchedAt[site];
    if (at == null || clock.now().difference(at) >= interval)
      unawaited(fetch(site));
  }

  Future<void> refreshIndex() async {
    try {
      final index = await api.outageIndex();
      if (_disposed) return;
      _outages.value = Map.unmodifiable(index);
      notifyListeners();
    } catch (e) {
      debugPrint('outage index: $e');
    }
  }

  /// Fetches [site]'s status, unless one is under way or (without [force])
  /// it was fetched within [minRefetch].
  Future<void> fetch(String site, {bool force = false}) {
    final running = _inFlight[site];
    if (running != null) return running;
    final at = _fetchedAt[site];
    if (!force && at != null && clock.now().difference(at) < minRefetch)
      return Future.value();
    final future = () async {
      try {
        final status = await api.siteStatus(site);
        _fetchedAt[site] = clock.now();
        if (_disposed) return;
        _statuses.value = Map.unmodifiable({..._statuses.value, site: status});
        notifyListeners();
      } catch (e) {
        _fetchedAt[site] = clock.now();
        debugPrint('$site status: $e');
      } finally {
        _inFlight.remove(site);
      }
    }();
    _inFlight[site] = future;
    return future;
  }

  /// [site]'s status, if fetched.
  rust.SiteStatusDto? statusOf(String site) =>
      _statuses.value[site.toUpperCase()];

  /// Whether [site]'s newest notice is under 24 h old, by the outage
  /// index (or its fetched status, if newer).
  @override
  bool hasRecentNotice(String site, int now) {
    site = site.toUpperCase();
    final listed = _outages.value[site];
    final issued = _statuses.value[site]?.ftm?.issuedEpoch.toInt();
    final newest = [
      ?listed,
      ?issued,
    ].fold<int?>(null, (a, b) => a == null || b > a ? b : a);
    return newest != null && isRecentNotice(newest, now);
  }

  @override
  void dispose() {
    _disposed = true;
    _timer?.cancel();
    _timer = null;
    _statuses.dispose();
    _outages.dispose();
    super.dispose();
  }
}

/// Whether a notice issued at [issuedEpoch] is recent at [now]: within a
/// day (or a little in the future, for clock skew).
bool isRecentNotice(int issuedEpoch, int now) =>
    now - issuedEpoch < noticeRecentSeconds;

/// `just now`, `12 min ago`, `2 h ago`, `3 days ago`.
String noticeAge(int issuedEpoch, int now) {
  final minutes = (now - issuedEpoch) ~/ 60;
  if (minutes < 1) return 'just now';
  if (minutes < 60) return '$minutes min ago';
  final hours = minutes ~/ 60;
  if (hours < 48) return '$hours h ago';
  return '${hours ~/ 24} days ago';
}

const _months = [
  'Jan',
  'Feb',
  'Mar',
  'Apr',
  'May',
  'Jun',
  'Jul',
  'Aug',
  'Sep',
  'Oct',
  'Nov',
  'Dec',
];

/// `Nov 5` (UTC).
String noticeDate(int epoch) {
  final t = DateTime.fromMillisecondsSinceEpoch(epoch * 1000, isUtc: true);
  return '${_months[t.month - 1]} ${t.day}';
}

/// What the status line adds about [status]'s site: the operating-state
/// headline when the radar is not operating, and, while it is [quiet] (no
/// recent scans, or a switch failed), its notice: a recent one with its
/// age, `KTBW: "WILL BE OFFLINE …" (2 h ago)`, an older one with its date,
/// `TJFK last notice, Nov 30: "…"`. `null` for nothing to add.
String? statusNote(
  rust.SiteStatusDto? status, {
  required bool quiet,
  required int now,
}) {
  if (status == null) return null;
  final ftm = status.ftm;
  final parts = [
    ?status.headline,
    if (quiet && ftm != null)
      isRecentNotice(ftm.issuedEpoch.toInt(), now)
          ? '${status.site}: "${ftm.oneLine}" (${noticeAge(ftm.issuedEpoch.toInt(), now)})'
          : '${status.site} last notice, ${noticeDate(ftm.issuedEpoch.toInt())}: "${ftm.oneLine}"',
  ];
  return parts.isEmpty ? null : parts.join(' · ');
}

/// The site tooltip's status lines for [site]: the scan mode and VCP, and
/// a recent notice (`Notice 2 h ago: …`), or the last one with its date
/// while the radar is [quiet] (`Last notice, Nov 5: …`). A badged site
/// whose notice is still loading reads `Notice 2 h ago`.
List<String> tooltipStatusLines(
  SiteStatusFeed? feed,
  String site, {
  required bool quiet,
  required int now,
}) {
  if (feed == null) return const [];
  final status = feed.statusOf(site);
  final summary = status?.gsm?.summary ?? '';
  final ftm = status?.ftm;
  final listed = feed.outages.value[site.toUpperCase()];
  final lines = <String>[if (summary.isNotEmpty) summary];
  if (ftm != null) {
    final issued = ftm.issuedEpoch.toInt();
    if (isRecentNotice(issued, now)) {
      lines.add('Notice ${noticeAge(issued, now)}: ${ftm.oneLine}');
    } else if (quiet) {
      lines.add('Last notice, ${noticeDate(issued)}: ${ftm.oneLine}');
    }
  } else if (listed != null && isRecentNotice(listed, now)) {
    lines.add('Notice ${noticeAge(listed, now)}');
  }
  return lines;
}

/// Makes a [SiteStatusFeed] available below: the status line, the site
/// tooltip and the pips' badges read it.
class SiteStatusScope extends InheritedNotifier<SiteStatusFeed> {
  const SiteStatusScope({
    super.key,
    required SiteStatusFeed feed,
    required super.child,
  }) : super(notifier: feed);

  /// The feed, rebuilding [context] when it changes.
  static SiteStatusFeed? maybeOf(BuildContext context) =>
      context.dependOnInheritedWidgetOfExactType<SiteStatusScope>()?.notifier;

  /// The feed, without a dependency (for event handlers).
  static SiteStatusFeed? read(BuildContext context) =>
      context.getInheritedWidgetOfExactType<SiteStatusScope>()?.notifier;
}
