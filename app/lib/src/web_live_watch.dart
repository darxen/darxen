import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart'
    show PlatformInt64Util;
import 'package:http/http.dart' as http;

import 'perf.dart';

import 'browser_frame_store.dart';
import 'clock.dart';
import 'rust/api/live.dart';
import 'rust/api/radar.dart' as radar;
import 'rust/api/web_live.dart' as rust;

/// The server's base URL: `--dart-define=DARXEN_HTTPS_BASE=…`. On the web it
/// defaults to `/tgftp`, a same-origin path (the Cloudflare Pages proxy or
/// `darxend`), since tgftp sends no CORS headers; elsewhere to the NWS
/// server itself.
const httpsBaseOverride = String.fromEnvironment('DARXEN_HTTPS_BASE');

String defaultHttpsBase() => httpsBaseOverride.isNotEmpty
    ? httpsBaseOverride
    : kIsWeb
    ? '/tgftp'
    : 'https://tgftp.nws.noaa.gov';

/// The AWS bucket HD sources are read from: `--dart-define=DARXEN_AWS_L3_BASE=…`
/// (a test server), else the bucket itself, which sends CORS headers, so
/// the browser reads it directly.
const awsBaseOverride = String.fromEnvironment('DARXEN_AWS_L3_BASE');

String defaultAwsBase() => awsBaseOverride.isNotEmpty
    ? awsBaseOverride
    : 'https://unidata-nexrad-level3.s3.amazonaws.com';

/// An HD source's keys in the bucket, as a ring (`api::web_live::HdRing`).
abstract interface class HdKeys {
  /// The listings a poll at [now] (Unix seconds) needs.
  List<String> listUrls(int now);

  /// Adds the listings' keys; the ring, newest first. Throws on a body that
  /// is not a listing.
  List<rust.RingSlotDto> ingest(List<String> listings, int now);

  /// Where slot [seq]'s object is; `null` if not listed.
  String? objectUrl(int seq);
}

class _RustHdKeys implements HdKeys {
  _RustHdKeys(String uri, String base)
    : _ring = rust.HdRing(sourceUri: uri, base: base);

  final rust.HdRing _ring;

  @override
  List<String> listUrls(int now) =>
      _ring.listUrls(nowEpoch: PlatformInt64Util.from(now));

  @override
  List<rust.RingSlotDto> ingest(List<String> listings, int now) =>
      _ring.ingest(listings: listings, nowEpoch: PlatformInt64Util.from(now));

  @override
  String? objectUrl(int seq) => _ring.objectUrl(seq: seq);
}

/// The Rust side of [WebLiveWatch] (`api::web_live`, plus the in-memory
/// frame store in `api::radar`). Tests pass fakes instead of loading Rust.
class WebLiveApi {
  const WebLiveApi({
    this.parseSource = _parseSource,
    this.parseIndex = _parseIndex,
    this.inspect = _inspect,
    this.classify = _classify,
    this.nextDelaySecs = _nextDelaySecs,
    this.putFrame = _putFrame,
    this.retainFrames = _retainFrames,
    this.openHdKeys = _openHdKeys,
  });

  /// The bucket keys of HD source `uri` in the bucket at `base`.
  final HdKeys Function(String uri, String base) openHdKeys;

  final rust.LiveSourceSpec Function(String uri) parseSource;

  /// Ring slots, newest first; throws when the page is not a directory index.
  final List<rust.RingSlotDto> Function(String html) parseIndex;

  /// Validates a download of slot `seq` (listed at `mtime`); throws why not.
  final rust.WebFrameMeta Function(
    String uri,
    int seq,
    int mtime,
    Uint8List bytes,
  )
  inspect;
  final List<LiveFrameInfo> Function(List<rust.WebFrameMeta> window) classify;
  final int Function(
    int now,
    List<rust.WebFrameMeta> window,
    int errors,
    bool backfill,
    bool resumed,
  )
  nextDelaySecs;
  final void Function(String path, Uint8List bytes) putFrame;
  final void Function(String prefix, List<String> keep) retainFrames;

  static rust.LiveSourceSpec _parseSource(String uri) =>
      rust.parseLiveSource(uri: uri);
  static List<rust.RingSlotDto> _parseIndex(String html) =>
      rust.parseRingIndexHtml(html: html);
  static rust.WebFrameMeta _inspect(
    String uri,
    int seq,
    int mtime,
    Uint8List bytes,
  ) => rust.inspectFrameBytes(
    sourceUri: uri,
    seq: seq,
    mtimeEpoch: PlatformInt64Util.from(mtime),
    bytes: bytes,
  );
  static List<LiveFrameInfo> _classify(List<rust.WebFrameMeta> window) =>
      rust.classifyWebWindow(frames: window);
  static int _nextDelaySecs(
    int now,
    List<rust.WebFrameMeta> window,
    int errors,
    bool backfill,
    bool resumed,
  ) => rust.nextPollDelaySecs(
    nowEpoch: PlatformInt64Util.from(now),
    frames: window,
    consecutiveErrors: errors,
    backfill: backfill,
    resumed: resumed,
  );
  static void _putFrame(String path, Uint8List bytes) =>
      radar.putCachedFrameBytes(path: path, bytes: bytes);
  static void _retainFrames(String prefix, List<String> keep) =>
      radar.retainCachedFrames(prefix: prefix, keepPaths: keep);
  static HdKeys _openHdKeys(String uri, String base) => _RustHdKeys(uri, base);
}

/// Limits, as the native `CacheConfig::new` sets them.
const _minRecheck = Duration(seconds: 60);
const _maxFilesPerSync = 15;
const _maxFramesPerProduct = 60;

/// Resuming polls at once unless the last poll started this recently, as
/// the native `PollSchedule::resume_gap`.
const resumeGap = Duration(seconds: 20);
const _requestTimeout = Duration(seconds: 20);

/// A failed request or download, sorted as the native `FetchError` is.
class _Failure {
  _Failure.remote(this.message) : kind = _Kind.remote;
  _Failure.missing(this.message) : kind = _Kind.missing;
  _Failure.invalid(this.message) : kind = _Kind.invalid;
  _Failure.noFrames(this.message) : kind = _Kind.noFrames;

  final _Kind kind;
  final String message;

  /// The server, or the way to it, failed (not the data).
  bool get isRemote => kind == _Kind.remote || kind == _Kind.missing;

  /// As `FetchError::kind` sorts it.
  LiveErrorKind get errorKind => switch (kind) {
    _Kind.remote => LiveErrorKind.unreachable,
    _Kind.missing => LiveErrorKind.missing,
    _Kind.invalid => LiveErrorKind.badData,
    _Kind.noFrames => LiveErrorKind.noFrames,
  };

  @override
  String toString() => message;
}

enum _Kind { remote, missing, invalid, noFrames }

/// The most serious of [kinds] (the enum runs from least to most), as
/// `MonitorUpdate::error_kind` picks it; `null` for none.
@visibleForTesting
LiveErrorKind? worstErrorKind(Iterable<LiveErrorKind> kinds) => kinds.fold(
  null,
  (worst, k) => worst == null || k.index > worst.index ? k : worst,
);

/// A frame in the store: its name gives scan, mtime and slot; [meta] and the
/// in-memory copy in Rust come once it enters the window.
class _Stored {
  _Stored(this.path, this.scan, this.mtime, this.seq);

  final String path;
  final int scan;
  final int mtime;
  final int seq;
  rust.WebFrameMeta? meta;

  /// Whether this is the download of ring slot [slot], listed at [listed]:
  /// the native `CachedFrame::is_download_of`. HD frames stored while their
  /// rings had 251 slots carry the slot within that.
  bool isDownloadOf(int slot, int listed) =>
      (seq == slot || seq == slot % 251) && mtime == listed;

  /// `webcache://…/<scan>_<mtime>_<seq>.sn` → its three numbers.
  static _Stored? parse(String path) {
    final name = path.substring(path.lastIndexOf('/') + 1);
    if (!name.endsWith('.sn')) return null;
    final parts = name.substring(0, name.length - 3).split('_');
    if (parts.length != 3) return null;
    final [scan, mtime, seq] = parts.map(int.tryParse).toList();
    if (scan == null || mtime == null || seq == null) return null;
    return _Stored(path, scan, mtime, seq);
  }

  static int compare(_Stored a, _Stored b) => a.scan != b.scan
      ? a.scan.compareTo(b.scan)
      : a.mtime != b.mtime
      ? a.mtime.compareTo(b.mtime)
      : a.seq.compareTo(b.seq);
}

/// What a sync found, as the native `SyncReport`.
class _Sync {
  List<_Stored> frames = [];
  bool listed = false;
  int downloaded = 0;
  final errors = <_Failure>[];
}

/// Watches a `live://` source from the browser: the web app's
/// `LiveWatch`. It drives the native `RadarMonitor`'s poll loop with
/// browser HTTP, keeping frames in a [BrowserFrameStore] and the window's
/// bytes in Rust memory (`webcache://` paths for `parse_radar_file`), so
/// [LiveRadarController] and the views work unchanged.
///
/// * The first update is the stored window, without the network.
/// * Each poll lists `<base><remote dir>` and downloads the window's new
///   ring slots as `sn.NNNN?m=<mtime>`, so each generation of a slot is its
///   own URL: browser and edge caches can keep it forever.
/// * An HD source ([rust.LiveSourceSpec.hd]) lists and downloads from the
///   AWS bucket instead ([HdKeys]): one listing per poll after the first,
///   only of the keys after the newest.
/// * A cold start shows the newest scan before the rest of the window
///   arrives; a short window backfills, up to 15 downloads per poll.
/// * When the server cannot be reached, the update carries the stored
///   frames and `offline: true`.
/// * Polls follow `PollSchedule` (`next_poll_delay_secs`), as natively.
/// * [setPaused] holds them while the app is out of sight, as natively.
class WebLiveWatch {
  WebLiveWatch(
    this.uri, {
    required int frameCount,
    http.Client? client,
    BrowserFrameStore? store,
    this.api = const WebLiveApi(),
    String? baseUrl,
    String? awsBaseUrl,
  }) : _frameCount = frameCount.clamp(1, _maxFramesPerProduct),
       _syncedCount = frameCount.clamp(1, _maxFramesPerProduct),
       _client = client ?? Perf.httpClient(),
       _ownsClient = client == null,
       _store = store ?? BrowserFrameStore.platform(),
       _base = baseUrl ?? defaultHttpsBase() {
    spec = api.parseSource(uri);
    if (spec.hd) _hd = api.openHdKeys(uri, awsBaseUrl ?? defaultAwsBase());
  }

  final String uri;
  final WebLiveApi api;
  late final rust.LiveSourceSpec spec;
  final http.Client _client;
  final bool _ownsClient;
  final BrowserFrameStore _store;
  final String _base;
  int _frameCount;

  /// The bucket's keys, for an HD source.
  HdKeys? _hd;

  StreamController<LiveUpdate>? _updates;
  bool _stopped = false;
  bool _polling = false;
  bool _pollAgain = false;
  Timer? _timer;
  int _consecutiveErrors = 0;
  bool _backfill = false;

  /// The window the last poll synced. The first poll may take a fresh
  /// enough store as it is, as a quick reload should.
  int _syncedCount;
  bool _paused = false;

  /// The failures (if any) began with the first poll after a resume.
  bool _resumed = false;
  DateTime? _lastPollAt;
  DateTime? _nextPollAt;
  List<String> _inRust = const [];

  /// By path; loaded from the store on the first update.
  final _known = <String, _Stored>{};

  /// Starts watching and returns the updates. Cancelling the subscription
  /// stops the watch.
  Stream<LiveUpdate> subscribe() {
    final updates = _updates = StreamController<LiveUpdate>(onCancel: stop);
    unawaited(_start());
    return updates.stream;
  }

  /// Polls now instead of waiting for the next expected scan.
  void pollNow() {
    if (_stopped || _updates == null) return;
    if (_polling) {
      _pollAgain = true;
      return;
    }
    _timer?.cancel();
    unawaited(_poll());
  }

  /// Pauses polling while the app is out of sight, or resumes it, as the
  /// native `RadarMonitor::set_paused`: back in view, it polls at once for
  /// the scans missed, unless the last poll was under [resumeGap] ago, and
  /// errors retry sooner. A poll in progress finishes either way.
  void setPaused(bool paused) {
    if (paused == _paused) return;
    _paused = paused;
    if (_stopped) return;
    _timer?.cancel();
    _timer = null;
    if (paused) return;
    _consecutiveErrors = 0;
    _resumed = true;
    if (_polling || _updates == null) return; // its end schedules the next
    final now = clock.now();
    final last = _lastPollAt;
    var due = last == null ? now : last.add(resumeGap);
    final scheduled = _nextPollAt;
    if (scheduled != null && scheduled.isBefore(due)) due = scheduled;
    final wait = due.difference(now);
    _timer = Timer(
      wait.isNegative ? Duration.zero : wait,
      () => unawaited(_poll()),
    );
  }

  /// Resizes the window (at most 60): growing it downloads older scans.
  void setFrameCount(int n) {
    _frameCount = n.clamp(1, _maxFramesPerProduct);
    pollNow();
  }

  /// Stops polling, frees the window's bytes in Rust and closes the stream.
  void stop() {
    if (_stopped) return;
    _stopped = true;
    _timer?.cancel();
    if (_inRust.isNotEmpty) api.retainFrames(spec.cachePrefix, const []);
    _inRust = const [];
    if (_ownsClient) _client.close();
    unawaited(_updates?.close());
  }

  int get _now => clock.now().millisecondsSinceEpoch ~/ 1000;

  String get _checkedKey => '${spec.cachePrefix}.last_check';

  Future<void> _start() async {
    _polling = true; // a pollNow meanwhile waits for the first poll
    try {
      for (final key in await _store.keys(spec.cachePrefix)) {
        if (_Stored.parse(key) case final stored?) _known[key] = stored;
      }
      final listedAt = await _lastChecked();
      final window = await _load(_newest(_sorted(), _frameCount));
      if (_stopped) return;
      _emit(window, newFrames: 0, listedAt: listedAt, nextCheck: _now);
    } catch (e) {
      if (_stopped) return;
      _emit(
        const [],
        newFrames: 0,
        listedAt: null,
        nextCheck: _now,
        error: '$e',
        // Reading the browser's store failed.
        errorKind: LiveErrorKind.storage,
      );
    }
    _polling = false;
    _pollAgain = false;
    if (!_stopped) await _poll();
  }

  Future<int?> _lastChecked() async {
    final bytes = await _store.read(_checkedKey);
    return bytes == null ? null : int.tryParse(String.fromCharCodes(bytes));
  }

  List<_Stored> _sorted() => _known.values.toList()..sort(_Stored.compare);

  static List<_Stored> _newest(List<_Stored> frames, int n) =>
      frames.sublist((frames.length - n).clamp(0, frames.length));

  /// Gives each frame its meta and its bytes in Rust, reading the store for
  /// those not loaded yet. Unreadable ones are dropped from the store.
  Future<List<_Stored>> _load(List<_Stored> frames) async {
    final loaded = <_Stored>[];
    for (final f in frames) {
      if (f.meta == null || !_inRust.contains(f.path)) {
        final bytes = await _store.read(f.path);
        try {
          if (bytes == null) throw StateError('gone');
          f.meta ??= api.inspect(uri, f.seq, f.mtime, bytes);
          api.putFrame(f.path, bytes);
          _inRust = [..._inRust, f.path];
        } catch (_) {
          _known.remove(f.path);
          await _store.delete(f.path);
          continue;
        }
      }
      loaded.add(f);
    }
    return loaded;
  }

  Future<void> _poll() async {
    if (_stopped) return;
    _polling = true;
    final started = _lastPollAt = clock.now();
    final now = _now;
    final count = _frameCount;
    // Backfilling or a grown window: the stored frames can't say whether
    // the window is complete (some may be days old), so list.
    final relist = _backfill || count > _syncedCount;
    _syncedCount = count;
    _Sync? sync;
    _Failure? failure;
    try {
      sync = await _sync(now, count, relist: relist);
    } on _Failure catch (e) {
      failure = e;
    } catch (e) {
      failure = _Failure.remote('$e');
    }
    _polling = false;
    if (_stopped) return;

    final List<_Stored> frames;
    final bool failed;
    final bool offline;
    if (sync != null) {
      frames = sync.frames;
      offline = !sync.listed && sync.errors.isNotEmpty;
      failed =
          offline ||
          (sync.downloaded == 0 && sync.errors.any((e) => e.isRemote));
    } else {
      frames = const [];
      offline = false;
      failed = true;
    }
    _consecutiveErrors = failed ? _consecutiveErrors + 1 : 0;
    _backfill =
        sync != null &&
        sync.listed &&
        !failed &&
        frames.length < count &&
        sync.downloaded >= _maxFilesPerSync;
    final metas = [for (final f in frames) f.meta!];
    final delay = Duration(
      seconds: api.nextDelaySecs(
        now,
        metas,
        _consecutiveErrors,
        _backfill,
        _resumed,
      ),
    );
    if (!failed) _resumed = false;
    final errors = [...?sync?.errors, ?failure];
    _emit(
      frames,
      newFrames: sync?.downloaded ?? 0,
      listedAt: sync?.listed ?? false ? now : await _lastChecked(),
      nextCheck: now + delay.inSeconds,
      offline: offline,
      error: errors.isEmpty ? null : errors.join('; '),
      errorKind: worstErrorKind([for (final e in errors) e.errorKind]),
      noFrames: failure?.kind == _Kind.noFrames,
    );
    if (_stopped) return;
    if (_pollAgain) {
      _pollAgain = false;
      unawaited(_poll());
      return;
    }
    _nextPollAt = started.add(delay);
    if (_paused) return; // resuming schedules it
    final wait = delay - clock.now().difference(started);
    _timer = Timer(
      wait.isNegative ? Duration.zero : wait,
      () => unawaited(_poll()),
    );
  }

  /// The native `RadarCache::sync_with_progress`, over HTTP and the store.
  Future<_Sync> _sync(int now, int count, {required bool relist}) async {
    final cached = _sorted();
    final lastChecked = await _lastChecked();
    final recent =
        !relist &&
        lastChecked != null &&
        now >= lastChecked &&
        now - lastChecked < _minRecheck.inSeconds;
    if (recent && cached.length >= count) {
      return _Sync()..frames = await _load(_newest(cached, count));
    }

    final List<rust.RingSlotDto> ring;
    try {
      ring = await _list(now);
    } on _Failure catch (e) {
      if (cached.isEmpty) rethrow;
      return _Sync()
        ..frames = await _load(_newest(cached, count))
        ..errors.add(e);
    }
    await _store.write(_checkedKey, Uint8List.fromList('$now'.codeUnits));

    final sync = _Sync()..listed = true;
    var attempts = 0;
    for (final slot in ring.take(count)) {
      if (_stopped) return sync;
      final mtime = slot.mtimeEpoch.toInt();
      final have = cached
          .where((f) => f.isDownloadOf(slot.seq, mtime))
          .firstOrNull;
      if (have != null) {
        sync.frames.add(have);
        continue;
      }
      if (attempts == _maxFilesPerSync)
        break; // older ones wait for a later poll
      // The newest scan was just downloaded and older ones follow: show it.
      if (attempts == 1 && sync.downloaded == 1 && sync.frames.length == 1) {
        _emit(
          await _load(sync.frames),
          newFrames: 1,
          listedAt: now,
          nextCheck: now,
        );
      }
      attempts++;
      try {
        final bytes = await _retrieve(slot.seq, mtime);
        final rust.WebFrameMeta meta;
        try {
          meta = api.inspect(uri, slot.seq, mtime, bytes);
        } catch (e) {
          sync.errors.add(_Failure.invalid('$e'));
          continue;
        }
        await _store.write(meta.path, bytes);
        api.putFrame(meta.path, bytes);
        final stored = _Stored(
          meta.path,
          meta.scanTimeEpoch.toInt(),
          mtime,
          slot.seq,
        )..meta = meta;
        _known[meta.path] = stored;
        _inRust = [..._inRust, meta.path];
        sync.downloaded++;
        sync.frames.add(stored);
      } on _Failure catch (e) {
        sync.errors.add(e);
        break; // the server is struggling; don't press on
      }
    }

    if (sync.downloaded > 0) await _prune();
    final unique = {for (final f in sync.frames) f.path: f};
    sync.frames = await _load(unique.values.toList()..sort(_Stored.compare));
    if (sync.frames.isEmpty) {
      if (cached.isNotEmpty) {
        sync.frames = await _load(_newest(_sorted(), count));
      } else if (sync.errors.isNotEmpty) {
        throw sync.errors.removeLast();
      } else {
        throw _Failure.noFrames(
          'no frames available for ${spec.site} ${spec.productLabel}',
        );
      }
    }
    return sync;
  }

  /// Deletes the oldest stored frames beyond 60.
  Future<void> _prune() async {
    final all = _sorted();
    for (final f in all.take(
      (all.length - _maxFramesPerProduct).clamp(0, all.length),
    )) {
      _known.remove(f.path);
      await _store.delete(f.path);
    }
  }

  Uri _url(String path) {
    final url = '$_base$path';
    return url.startsWith('/') ? Uri.base.resolve(url) : Uri.parse(url);
  }

  Future<List<rust.RingSlotDto>> _list(int now) async {
    final hd = _hd;
    if (hd != null) return _listBucket(hd, now);
    final dir = spec.remoteDir;
    final response = await _get(_url(dir), dir);
    switch (response.statusCode) {
      case 200:
        try {
          return api.parseIndex(response.body);
        } catch (_) {
          throw _Failure.remote(
            'GET: $dir: the server did not answer with a directory index',
          );
        }
      // No such directory: the site does not carry the product.
      case 403 || 404:
        return const [];
      case final status:
        throw _Failure.remote('GET: $dir: HTTP $status');
    }
  }

  Future<List<rust.RingSlotDto>> _listBucket(HdKeys hd, int now) async {
    final bodies = <String>[];
    for (final url in hd.listUrls(now)) {
      final response = await _get(Uri.parse(url), url);
      if (response.statusCode != 200)
        throw _Failure.remote('GET: $url: HTTP ${response.statusCode}');
      bodies.add(response.body);
    }
    try {
      return hd.ingest(bodies, now);
    } catch (_) {
      throw _Failure.remote('GET: the bucket did not answer with a listing');
    }
  }

  Future<Uint8List> _retrieve(int seq, int mtime) async {
    final hd = _hd;
    if (hd != null) {
      final url = hd.objectUrl(seq);
      if (url == null) throw _Failure.missing('GET slot $seq: no such key');
      final response = await _get(Uri.parse(url), url);
      return switch (response.statusCode) {
        200 => response.bodyBytes,
        403 || 404 => throw _Failure.missing('GET $url: no such key'),
        final status => throw _Failure.remote('GET: $url: HTTP $status'),
      };
    }
    final file = '${spec.remoteDir}sn.${seq.toString().padLeft(4, '0')}';
    final response = await _get(_url('$file?m=$mtime'), file);
    return switch (response.statusCode) {
      200 => response.bodyBytes,
      // A missing file answers 301 (to the directory).
      301 || 302 || 404 => throw _Failure.missing('GET $file: no such file'),
      final status => throw _Failure.remote('GET: $file: HTTP $status'),
    };
  }

  Future<http.Response> _get(Uri url, String what) async {
    try {
      return await _client.get(url).timeout(_requestTimeout);
    } catch (e) {
      throw _Failure.remote('GET: $what: $e');
    }
  }

  void _emit(
    List<_Stored> frames, {
    required int newFrames,
    required int? listedAt,
    required int nextCheck,
    bool offline = false,
    String? error,
    LiveErrorKind? errorKind,
    bool noFrames = false,
  }) {
    final updates = _updates;
    if (_stopped || updates == null) return;
    final window = [for (final f in frames) f.meta!];
    final paths = [for (final f in window) f.path];
    // Rust keeps the window's bytes only, as the views load from there.
    if (!listEquals(paths, _inRust)) {
      api.retainFrames(spec.cachePrefix, paths);
      _inRust = paths;
    }
    updates.add(
      LiveUpdate(
        site: spec.site,
        product: spec.productLabel,
        frames: api.classify(window),
        newFrames: newFrames,
        listedAtEpoch: listedAt == null
            ? null
            : PlatformInt64Util.from(listedAt),
        nextCheckEpoch: PlatformInt64Util.from(nextCheck),
        offline: offline,
        error: error,
        errorKind: errorKind,
        transport: _hd == null ? 'HTTPS' : 'AWS',
        transportFallback: false,
        noFrames: noFrames,
      ),
    );
  }
}
