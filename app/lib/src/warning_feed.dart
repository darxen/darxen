import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart'
    show PlatformInt64, PlatformInt64Util;
import 'package:http/http.dart' as http;

import 'perf.dart';

import 'clock.dart';
import 'rust/api/warnings.dart' as rust;
import 'rust/api/warnings.dart' show WarningDetail, WarningShape;

export 'rust/api/warnings.dart' show WarningDetail, WarningShape;

/// Where warning messages are kept and replayed: the Rust [rust.WarningSet]
/// in the app, a fake in tests (which run without the Rust library).
abstract interface class WarningStore {
  /// The NWS history query for warnings sent between two times (seconds).
  String historyUrl(int startEpoch, int endEpoch);

  /// The NWS query for warnings in effect now.
  String activeUrl();

  /// IEM's polygons in effect at [epoch].
  String iemUrl(int epoch);

  /// Adds an NWS alerts page; returns the next page's URL.
  Future<String?> ingestNws(String json);

  /// Adds an IEM `sbw.geojson` snapshot.
  Future<void> ingestIem(String json);

  /// Forgets events that ended before [epoch].
  void pruneBefore(int epoch);

  /// The polygons in effect at [epoch] around a radar, least severe first.
  List<WarningShape> activeAt(int epoch, double siteLat, double siteLon);

  /// The most severe warning at [epoch] whose polygon holds the point
  /// ([xKm], [yKm]) from the radar.
  WarningDetail? hitTest(
    int epoch,
    double siteLat,
    double siteLon,
    double xKm,
    double yKm,
  );
}

/// [WarningStore] on the Rust side.
class RustWarningStore implements WarningStore {
  RustWarningStore() : _set = rust.WarningSet();

  final rust.WarningSet _set;

  static PlatformInt64 _t(int epoch) => PlatformInt64Util.from(epoch);

  @override
  String historyUrl(int startEpoch, int endEpoch) => rust.nwsWarningHistoryUrl(
    startEpoch: _t(startEpoch),
    endEpoch: _t(endEpoch),
  );

  @override
  String activeUrl() => rust.nwsActiveWarningsUrl();

  @override
  String iemUrl(int epoch) => rust.iemWarningsUrl(epochSecs: _t(epoch));

  @override
  Future<String?> ingestNws(String json) => _set.ingestNws(json: json);

  @override
  Future<void> ingestIem(String json) => _set.ingestIem(json: json);

  @override
  void pruneBefore(int epoch) => _set.pruneBefore(epochSecs: _t(epoch));

  @override
  List<WarningShape> activeAt(int epoch, double siteLat, double siteLon) =>
      _set.activeAt(epochSecs: _t(epoch), siteLat: siteLat, siteLon: siteLon);

  @override
  WarningDetail? hitTest(
    int epoch,
    double siteLat,
    double siteLon,
    double xKm,
    double yKm,
  ) => _set.hitTest(
    epochSecs: _t(epoch),
    siteLat: siteLat,
    siteLon: siteLon,
    xKm: xKm,
    yKm: yKm,
  );
}

/// The `User-Agent` the NWS API asks clients for. Browsers don't let pages
/// set one, so the web sends its own.
const warningUserAgent = 'Darxen/0.1 (+https://github.com/darxen/darxen)';

/// Fetches storm-based warnings for the radar on screen and keeps a
/// [WarningStore] current.
///
/// * [cover] with the loop's oldest and newest scan times: the first call,
///   and any that reaches further back, fetch the NWS history from
///   [historyLead] before the oldest frame (warnings issued earlier may still
///   be in effect) to now, following `pagination.next`.
/// * Then `/alerts/active` is polled every [pollInterval] while the app is
///   in the foreground ([setForeground]).
/// * After two NWS failures in a row, the same poll fetches IEM's polygons
///   for the newest frame instead, and the next poll tries NWS again.
/// * After each fetch, events that ended before the oldest frame are
///   pruned, and [revision] ticks.
class WarningFeed {
  WarningFeed({
    required this.store,
    http.Client? client,
    this.pollInterval = const Duration(seconds: 60),
    this.historyLead = const Duration(hours: 2),
    this.maxPages = 20,
    this.iemOnly = false,
    this.iemSample = const Duration(minutes: 10),
    Map<String, String>? headers,
  }) : _client = client ?? Perf.httpClient(),
       _headers =
           headers ??
           {
             'Accept': 'application/geo+json',
             if (!kIsWeb) 'User-Agent': warningUserAgent,
           };

  final WarningStore store;
  final http.Client _client;
  final Map<String, String> _headers;
  final Duration pollInterval;
  final Duration historyLead;

  /// A guard against a server that never stops paging.
  final int maxPages;

  /// For an archive replay: IEM only, since the NWS API keeps about a week
  /// of history. IEM's polygons in effect at times [iemSample] apart are
  /// fetched across the loop (each sample once), and each poll asks for
  /// the current (simulated) time.
  final bool iemOnly;
  final Duration iemSample;

  /// IEM sample times already fetched ([iemOnly]).
  final _iemSampled = <int>{};

  final ValueNotifier<int> _revision = ValueNotifier(0);

  /// Ticks whenever the store may have changed.
  ValueListenable<int> get revision => _revision;

  /// The feed the newest data came from: `NWS` or `IEM`.
  String get source => _source;
  String _source = 'NWS';

  /// NWS requests that failed in a row.
  @visibleForTesting
  int get failures => _failures;
  int _failures = 0;

  int? _oldest;
  int? _newest;

  /// The oldest frame time history was fetched for.
  int? _coveredFrom;

  Timer? _timer;
  bool _foreground = true;
  bool _disposed = false;
  Future<void>? _history;

  /// Whether polling is running.
  @visibleForTesting
  bool get polling => _timer?.isActive ?? false;

  int get _now => clock.now().millisecondsSinceEpoch ~/ 1000;

  /// The loop on screen spans [oldestEpoch]..[newestEpoch] (scan times,
  /// seconds).
  Future<void> cover({required int oldestEpoch, required int newestEpoch}) {
    if (_disposed) return Future.value();
    _oldest = oldestEpoch;
    _newest = newestEpoch;
    _startPolling();
    if (iemOnly) return _history = _fetchIemSpan(oldestEpoch, newestEpoch);
    final covered = _coveredFrom;
    if (covered != null && oldestEpoch >= covered)
      return _history ?? Future.value();
    _coveredFrom = oldestEpoch;
    return _history = _fetchHistory(oldestEpoch - historyLead.inSeconds);
  }

  /// Polls only while the app is in the foreground; coming back polls at
  /// once.
  void setForeground(bool foreground) {
    if (foreground == _foreground || _disposed) return;
    _foreground = foreground;
    if (!foreground) {
      _timer?.cancel();
      _timer = null;
    } else if (_oldest != null) {
      _startPolling();
      unawaited(poll());
    }
  }

  void _startPolling() {
    if (!_foreground || _disposed || polling) return;
    _timer = Timer.periodic(pollInterval, (_) => unawaited(poll()));
  }

  Future<String> _get(String url) async {
    final response = await _client.get(Uri.parse(url), headers: _headers);
    if (response.statusCode != 200) {
      throw http.ClientException('HTTP ${response.statusCode}', Uri.parse(url));
    }
    return response.body;
  }

  Future<void> _fetchHistory(int startEpoch) async {
    String? url = store.historyUrl(startEpoch, _now);
    try {
      for (var page = 0; url != null && page < maxPages && !_disposed; page++) {
        url = await store.ingestNws(await _get(url));
      }
      _succeeded('NWS');
    } catch (error) {
      debugPrint('warnings: history fetch failed: $error');
      await _failed();
    }
  }

  /// IEM's polygons at [iemSample] steps from [from] to [to], and at [to]:
  /// the samples not fetched before.
  Future<void> _fetchIemSpan(int from, int to) async {
    final step = iemSample.inSeconds;
    final times = <int>{
      for (var t = from - from % step; t < to; t += step) t,
      to,
    }.difference(_iemSampled);
    var fetched = false;
    for (final t in times.toList()..sort()) {
      if (_disposed) return;
      try {
        await store.ingestIem(await _get(store.iemUrl(t)));
        _iemSampled.add(t);
        fetched = true;
      } catch (error) {
        debugPrint('warnings: IEM fetch failed: $error');
      }
    }
    if (fetched) _succeeded('IEM');
  }

  /// One poll: the NWS active warnings, or IEM after two NWS failures (in
  /// a replay, IEM at the simulated now).
  Future<void> poll() async {
    if (_disposed || !_foreground) return;
    if (iemOnly) return _fetchIemSpan(_now, _now);
    try {
      await store.ingestNws(await _get(store.activeUrl()));
      _succeeded('NWS');
    } catch (error) {
      debugPrint('warnings: NWS poll failed: $error');
      await _failed();
    }
  }

  void _succeeded(String source) {
    if (_disposed) return;
    if (source == 'NWS') _failures = 0;
    _source = source;
    final oldest = _oldest;
    if (oldest != null) store.pruneBefore(oldest);
    _revision.value++;
  }

  Future<void> _failed() async {
    _failures++;
    if (_failures < 2 || _disposed) return;
    final at = _newest ?? _now;
    try {
      await store.ingestIem(await _get(store.iemUrl(at)));
      _succeeded('IEM');
    } catch (error) {
      debugPrint('warnings: IEM fetch failed: $error');
    }
  }

  void dispose() {
    _disposed = true;
    _timer?.cancel();
    _revision.dispose();
  }
}

/// The warning layer: the [feed], whether it is shown (`W`), and the
/// polygons at each frame's time, kept until the feed changes.
class WarningLayer extends ChangeNotifier {
  WarningLayer(this.feed) {
    feed.revision.addListener(_onRevision);
  }

  final WarningFeed feed;
  WarningStore get store => feed.store;

  bool _visible = true;
  bool get visible => _visible;

  void toggle() {
    _visible = !_visible;
    notifyListeners();
  }

  void _onRevision() {
    _shapes.clear();
    notifyListeners();
  }

  /// [shapesAt], for the frames of a loop.
  final Map<(int, double, double), List<WarningShape>> _shapes = {};

  /// More than the longest loop.
  static const _maxShapes = 100;

  /// The polygons in effect at [epoch] around a radar.
  List<WarningShape> shapesAt(int epoch, double siteLat, double siteLon) {
    final key = (epoch, siteLat, siteLon);
    final known = _shapes[key];
    if (known != null) return known;
    if (_shapes.length >= _maxShapes) _shapes.remove(_shapes.keys.first);
    try {
      return _shapes[key] = store.activeAt(epoch, siteLat, siteLon);
    } catch (error) {
      debugPrint('warnings: $error');
      return const []; // not kept: it may work the next time
    }
  }

  /// The warning at a point, if the layer is shown.
  WarningDetail? hitTest(
    int epoch,
    double siteLat,
    double siteLon,
    double xKm,
    double yKm,
  ) {
    if (!_visible) return null;
    try {
      return store.hitTest(epoch, siteLat, siteLon, xKm, yKm);
    } catch (error) {
      debugPrint('warnings: $error');
      return null;
    }
  }

  @override
  void dispose() {
    feed.revision.removeListener(_onRevision);
    feed.dispose();
    super.dispose();
  }
}

/// Makes a [WarningLayer] available to the viewports below.
class WarningScope extends InheritedNotifier<WarningLayer> {
  const WarningScope({
    super.key,
    required WarningLayer layer,
    required super.child,
  }) : super(notifier: layer);

  /// The layer, rebuilding [context] when it changes.
  static WarningLayer? maybeOf(BuildContext context) =>
      context.dependOnInheritedWidgetOfExactType<WarningScope>()?.notifier;

  /// The layer, without a dependency.
  static WarningLayer? read(BuildContext context) =>
      context.getInheritedWidgetOfExactType<WarningScope>()?.notifier;
}

/// `2 tornado · 3 severe`: the warnings in [shapes] counted by kind, most
/// severe first, each event once; `(IEM)` when any came from IEM. `null`
/// for none.
String? warningSummary(Iterable<WarningShape> shapes) {
  final byKind = <String, (int, Set<String>)>{};
  var iem = false;
  for (final s in shapes) {
    final entry = byKind.putIfAbsent(
      s.shortName,
      () => (s.severity, <String>{}),
    );
    entry.$2.add(s.key);
    iem |= s.source == 'IEM';
  }
  if (byKind.isEmpty) return null;
  final kinds = byKind.entries.toList()
    ..sort((a, b) => b.value.$1.compareTo(a.value.$1));
  final text = kinds.map((e) => '${e.value.$2.length} ${e.key}').join(' · ');
  return iem ? '$text (IEM)' : text;
}
