/// Opt-in profiling: timeline events from Dart and Rust on one clock, frame
/// timings, CPU and memory samples, written as a Chrome trace with a
/// summary that runs can be compared by (`docs/performance.md`).
///
/// Off by default. Switch it on with `--dart-define=DARXEN_PROFILE=true` or,
/// on desktop, the `DARXEN_PROFILE=1` environment variable (which also
/// switches on Rust's spans). While off, every hook is one static `bool`
/// read.
///
/// With it on, on desktop:
/// * Ctrl+Shift+P writes the trace so far to
///   `~/.cache/darxen/perf/trace-<time>.json` (or `DARXEN_PROFILE_OUT`).
/// * `DARXEN_PROFILE_EXIT_AFTER=<seconds>` writes it and quits that long
///   after start: a headless startup measurement.
///
/// Open a trace in `ui.perfetto.dev`. Its `summary` holds the numbers
/// `tools/perf_compare.py` compares.
library;

import 'dart:async';
import 'dart:convert';
import 'dart:developer' as developer;
import 'dart:math' as math;
import 'dart:ui' show FramePhase, FrameTiming;

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:http/http.dart' as http;

import 'perf_platform_web.dart'
    if (dart.library.io) 'perf_platform_io.dart'
    as platform;
import 'rust/api/perf.dart' as rust;

const _profileDefine = bool.fromEnvironment('DARXEN_PROFILE');

/// One recorded event, Dart's or Rust's.
class PerfRecord {
  PerfRecord({
    required this.kind,
    required this.cat,
    required this.name,
    required this.tsUs,
    this.durUs = 0,
    this.value = 0,
    required this.track,
    this.args = const {},
  });

  /// `span`, `instant` or `counter`.
  final String kind;
  final String cat;
  final String name;

  /// Microseconds since the Unix epoch.
  final int tsUs;
  final int durUs;
  final double value;

  /// `dart`, `ui`, `raster`, or `rust:<tid>`.
  final String track;
  final Map<String, Object?> args;

  int get endUs => tsUs + durUs;
}

/// A span in progress: [end] records it. Inert while profiling is off.
class PerfSpan {
  PerfSpan._(this._cat, this._name, this._startUs, this._args);

  static final _inert = PerfSpan._('', '', 0, null);

  final String _cat;
  final String _name;
  final int _startUs;
  final Map<String, Object?>? _args;

  void end([Map<String, Object?>? args]) {
    final base = _args;
    if (base == null) return;
    Perf._add(
      PerfRecord(
        kind: 'span',
        cat: _cat,
        name: _name,
        tsUs: _startUs,
        durUs: Perf.nowUs() - _startUs,
        track: 'dart',
        args: {...base, ...?args},
      ),
    );
  }
}

/// JSON for a trace: anything else in an event's details (a `BigInt` scan
/// time on the web, an enum) as its string.
const _json = JsonEncoder(_toJson);

Object? _toJson(Object? value) => '$value';

abstract final class Perf {
  /// Whether events are recorded. Read by every hook.
  static bool enabled = _profileDefine;

  /// Events kept at most; later ones are counted and dropped.
  static const maxEvents = 500000;

  static final _events = <PerfRecord>[];
  static int dropped = 0;
  static final _once = <String>{};
  static final _rustThreads = <int, String>{};
  static int? _bootUs;
  static int _frameClockOffsetUs = 0;
  static Timer? _sampler;
  static int? _lastCpuUs;
  static int? _lastCpuAt;
  static bool _started = false;

  static int nowUs() => DateTime.now().microsecondsSinceEpoch;

  /// When [boot] ran (main's first line), if profiling.
  static int? get bootUs => _bootUs;

  /// First thing in `main`: reads `DARXEN_PROFILE` and marks the start.
  static void boot() {
    final env = platform.perfEnv('DARXEN_PROFILE');
    if (env != null && env.isNotEmpty && env != '0') enabled = true;
    if (!enabled) return;
    _bootUs = nowUs();
    instant('startup', 'main.start');
  }

  /// After `RustLib.init`: switches Rust's spans on and starts frame
  /// timings, CPU and memory samples, the Ctrl+Shift+P dump and
  /// `DARXEN_PROFILE_EXIT_AFTER`. Safe to call more than once.
  static void start() {
    if (!enabled || _started) return;
    _started = true;
    _bootUs ??= nowUs();
    rust.perfSetEnabled(on_: true);
    _frameClockOffsetUs = nowUs() - developer.Timeline.now;
    final binding = WidgetsFlutterBinding.ensureInitialized();
    binding.addTimingsCallback(_onTimings);
    unawaited(
      binding.waitUntilFirstFrameRasterized.then(
        (_) => once('startup', 'first_frame_rasterized'),
      ),
    );
    _sampler = Timer.periodic(
      const Duration(milliseconds: 250),
      (_) => _sample(),
    );
    _sample();
    HardwareKeyboard.instance.addHandler(_onKey);
    platform.perfExpose(() => _json.convert(export()));
    final exitAfter = double.tryParse(
      platform.perfEnv('DARXEN_PROFILE_EXIT_AFTER') ?? '',
    );
    if (exitAfter != null) {
      Timer(Duration(milliseconds: (exitAfter * 1000).round()), () async {
        await dump(platform.perfEnv('DARXEN_PROFILE_OUT'));
        platform.perfExit();
      });
    }
  }

  /// Stops sampling and frame timings (tests).
  static void stop() {
    if (!_started) return;
    _started = false;
    _sampler?.cancel();
    _sampler = null;
    WidgetsBinding.instance.removeTimingsCallback(_onTimings);
    HardwareKeyboard.instance.removeHandler(_onKey);
  }

  /// Forgets everything recorded so far, Rust's too.
  static void reset() {
    _events.clear();
    _once.clear();
    dropped = 0;
    if (enabled) rust.perfTakeEvents();
  }

  static void _add(PerfRecord record) {
    if (_events.length < maxEvents) {
      _events.add(record);
    } else {
      dropped++;
    }
  }

  static PerfSpan begin(
    String cat,
    String name, [
    Map<String, Object?> args = const {},
  ]) => enabled ? PerfSpan._(cat, name, nowUs(), args) : PerfSpan._inert;

  /// Times [body], ending when its future completes (either way).
  static Future<T> span<T>(
    String cat,
    String name,
    Future<T> Function() body, [
    Map<String, Object?> args = const {},
  ]) async {
    if (!enabled) return body();
    final s = begin(cat, name, args);
    try {
      return await body();
    } finally {
      s.end();
    }
  }

  static T syncSpan<T>(
    String cat,
    String name,
    T Function() body, [
    Map<String, Object?> args = const {},
  ]) {
    if (!enabled) return body();
    final s = begin(cat, name, args);
    try {
      return body();
    } finally {
      s.end();
    }
  }

  static void instant(
    String cat,
    String name, [
    Map<String, Object?> args = const {},
  ]) {
    if (!enabled) return;
    _add(
      PerfRecord(
        kind: 'instant',
        cat: cat,
        name: name,
        tsUs: nowUs(),
        track: 'dart',
        args: args,
      ),
    );
  }

  /// [instant], the first time only: startup milestones.
  static void once(
    String cat,
    String name, [
    Map<String, Object?> args = const {},
  ]) {
    if (!enabled || !_once.add('$cat/$name')) return;
    instant(cat, name, args);
  }

  static void counter(String name, double value) {
    if (!enabled) return;
    _add(
      PerfRecord(
        kind: 'counter',
        cat: 'sample',
        name: name,
        tsUs: nowUs(),
        value: value,
        track: 'dart',
      ),
    );
  }

  /// A traced HTTP client (`net` spans) while profiling, else a plain one.
  static http.Client httpClient() =>
      enabled ? _TracedClient(http.Client()) : http.Client();

  static void _sample() {
    final rss = platform.perfRssBytes();
    if (rss != null) counter('rss_mb', rss / (1 << 20));
    final cpu = platform.perfCpuMicros();
    final at = nowUs();
    if (cpu != null) {
      final lastCpu = _lastCpuUs, lastAt = _lastCpuAt;
      if (lastCpu != null && lastAt != null && at > lastAt) {
        // 100 = one core busy.
        counter('cpu_pct', 100 * (cpu - lastCpu) / (at - lastAt));
      }
      _lastCpuUs = cpu;
      _lastCpuAt = at;
    }
    final threads = platform.perfThreadCount();
    if (threads != null) counter('threads', threads.toDouble());
  }

  static void _onTimings(List<FrameTiming> timings) {
    for (final t in timings) {
      int at(int engineUs) => engineUs + _frameClockOffsetUs;
      final buildStart = at(t.timestampInMicroseconds(FramePhase.buildStart));
      final rasterStart = at(t.timestampInMicroseconds(FramePhase.rasterStart));
      final vsync = at(t.timestampInMicroseconds(FramePhase.vsyncStart));
      final args = {
        'frame': t.frameNumber,
        'build_ms': t.buildDuration.inMicroseconds / 1000,
        'raster_ms': t.rasterDuration.inMicroseconds / 1000,
        'vsync_overhead_ms': t.vsyncOverhead.inMicroseconds / 1000,
        'total_ms': t.totalSpan.inMicroseconds / 1000,
        'vsync_us': vsync,
      };
      _add(
        PerfRecord(
          kind: 'span',
          cat: 'frame',
          name: 'build',
          tsUs: buildStart,
          durUs: t.buildDuration.inMicroseconds,
          track: 'ui',
          args: args,
        ),
      );
      _add(
        PerfRecord(
          kind: 'span',
          cat: 'frame',
          name: 'raster',
          tsUs: rasterStart,
          durUs: t.rasterDuration.inMicroseconds,
          track: 'raster',
          args: {'frame': t.frameNumber},
        ),
      );
    }
  }

  static bool _onKey(KeyEvent event) {
    if (event is KeyDownEvent &&
        event.logicalKey == LogicalKeyboardKey.keyP &&
        HardwareKeyboard.instance.isControlPressed &&
        HardwareKeyboard.instance.isShiftPressed) {
      unawaited(dump(platform.perfEnv('DARXEN_PROFILE_OUT')));
      return true;
    }
    return false;
  }

  /// Dart's own spans and instants (not frames, not Rust's) that started at
  /// or after [sinceUs], among the newest [scan] recorded: what a scenario
  /// waits on.
  static Iterable<PerfRecord> recent(int sinceUs, {int scan = 4000}) sync* {
    for (var i = _events.length - 1; i >= 0 && scan-- > 0; i--) {
      final e = _events[i];
      if (e.track == 'dart' && e.tsUs >= sinceUs) yield e;
    }
  }

  /// Pulls Rust's events into the record. Call before reading [events].
  static void collect() {
    if (!enabled) return;
    for (final e in rust.perfTakeEvents()) {
      _add(
        PerfRecord(
          kind: e.kind,
          cat: e.cat,
          name: e.name,
          tsUs: e.tsUs.toInt(),
          durUs: e.durUs.toInt(),
          value: e.value,
          track: 'rust:${e.tid}',
          args: {for (final a in e.args) a.key: a.value},
        ),
      );
    }
    for (final t in rust.perfThreadNames()) {
      _rustThreads[t.tid.toInt()] = t.name;
    }
  }

  /// Everything recorded, Rust's included, by start time.
  static List<PerfRecord> events() {
    collect();
    return [..._events]..sort((a, b) => a.tsUs.compareTo(b.tsUs));
  }

  /// The trace and its summary, as `{traceEvents, summary}`.
  static Map<String, Object?> export({String label = ''}) {
    final all = events();
    return {
      'traceEvents': _chromeEvents(all),
      'displayTimeUnit': 'ms',
      'summary': PerfSummary(
        all,
        bootUs: _bootUs,
        dropped: dropped,
      ).toJson(label: label),
    };
  }

  /// Writes [export] to [path] (default `~/.cache/darxen/perf/`); returns
  /// the path, or null where there are no files (the web).
  static Future<String?> dump([String? path]) async {
    final dir = platform.perfDefaultDir();
    final target =
        path ??
        (dir == null
            ? null
            : '$dir/trace-${DateTime.now().toUtc().toIso8601String().replaceAll(':', '')}.json');
    if (target == null) return null;
    await platform.perfWriteFile(target, _json.convert(export()));
    // ignore: avoid_print
    print('darxen: profile written to $target');
    return target;
  }

  static List<Map<String, Object?>> _chromeEvents(List<PerfRecord> all) {
    const pid = 1;
    const dartTids = {'dart': 100001, 'ui': 100002, 'raster': 100003};
    int tidOf(String track) =>
        dartTids[track] ?? int.tryParse(track.substring(5)) ?? 0;
    return [
      for (final MapEntry(:key, :value) in {
        'dart (main isolate)': 100001,
        'frame build (ui)': 100002,
        'frame raster': 100003,
      }.entries)
        {
          'ph': 'M',
          'name': 'thread_name',
          'pid': pid,
          'tid': value,
          'args': {'name': key},
        },
      for (final MapEntry(:key, :value) in _rustThreads.entries)
        {
          'ph': 'M',
          'name': 'thread_name',
          'pid': pid,
          'tid': key,
          'args': {'name': 'rust $value'},
        },
      for (final e in all)
        {
          'cat': e.cat,
          'name': e.name,
          'pid': pid,
          'tid': tidOf(e.track),
          'ts': e.tsUs,
          ...switch (e.kind) {
            'span' => {'ph': 'X', 'dur': e.durUs},
            'counter' => {'ph': 'C'},
            _ => {'ph': 'i', 's': 't'},
          },
          'args': e.kind == 'counter' ? {'value': e.value} : e.args,
        },
    ];
  }
}

/// Numbers to compare runs by, from a list of [PerfRecord]s.
///
/// * `milestones`: each `startup` instant, ms after `main.start`.
/// * `spans`: per `cat/name`, count and ms (total, p50, p95, max).
/// * `phases`: per `phase` span (a scenario step), its frames (build,
///   raster and total ms: p50, p90, p99, max; frames over 16.7 and 33 ms),
///   CPU, memory, requests and spans.
/// * `net`: every request to a server: count, bytes, repeats of one URL.
class PerfSummary {
  PerfSummary(this.events, {this.bootUs, this.dropped = 0});

  final List<PerfRecord> events;
  final int? bootUs;
  final int dropped;

  static double _ms(num us) => (us / 1000 * 100).round() / 100;

  static Map<String, Object?> _stats(List<num> values, {bool ms = true}) {
    if (values.isEmpty) return {'count': 0};
    final sorted = [...values]..sort();
    num q(double p) =>
        sorted[math.min(sorted.length - 1, (p * sorted.length).floor())];
    double f(num v) => ms ? _ms(v) : (v * 100).round() / 100;
    return {
      'count': sorted.length,
      'total': f(sorted.fold<num>(0, (a, b) => a + b)),
      'p50': f(q(0.5)),
      'p90': f(q(0.9)),
      'p99': f(q(0.99)),
      'max': f(sorted.last),
    };
  }

  Map<String, Object?> _frames(Iterable<PerfRecord> inRange) {
    final builds = inRange.where((e) => e.cat == 'frame' && e.name == 'build');
    final raster = [
      for (final e in inRange)
        if (e.cat == 'frame' && e.name == 'raster') e.durUs,
    ];
    final totals = [
      for (final e in builds) (e.args['total_ms']! as num) * 1000,
    ];
    // What limits the frame rate: the slower of the two threads.
    final slower = [
      for (final e in builds)
        math.max(
              e.args['build_ms']! as num,
              (e.args['raster_ms'] as num?) ?? 0,
            ) *
            1000,
    ];
    final vsyncs = [for (final e in builds) e.args['vsync_us']! as int]..sort();
    final gaps = [
      for (var i = 1; i < vsyncs.length; i++) vsyncs[i] - vsyncs[i - 1],
    ];
    return {
      'count': totals.length,
      'build_ms': _stats([for (final e in builds) e.durUs]),
      'raster_ms': _stats(raster),
      'total_ms': _stats(totals),
      'interval_ms': _stats(gaps),
      'slower_thread_ms': _stats(slower),
      // Over a 60 Hz or 30 Hz budget on either thread.
      'over_16ms': slower.where((t) => t > 16667).length,
      'over_33ms': slower.where((t) => t > 33333).length,
    };
  }

  static Map<String, Object?> _samples(Iterable<PerfRecord> inRange) {
    List<double> of(String name) => [
      for (final e in inRange)
        if (e.kind == 'counter' && e.name == name) e.value,
    ];
    final cpu = of('cpu_pct'), rss = of('rss_mb'), threads = of('threads');
    double avg(List<double> v) => v.isEmpty
        ? 0
        : (v.reduce((a, b) => a + b) / v.length * 10).round() / 10;
    double max(List<double> v) =>
        v.isEmpty ? 0 : (v.reduce(math.max) * 10).round() / 10;
    return {
      'cpu_pct_avg': avg(cpu),
      'cpu_pct_max': max(cpu),
      'rss_mb_max': max(rss),
      'rss_mb_end': rss.isEmpty ? 0 : (rss.last * 10).round() / 10,
      'threads_max': max(threads),
    };
  }

  static Map<String, Object?> _spans(Iterable<PerfRecord> inRange) {
    final by = <String, List<int>>{};
    for (final e in inRange) {
      if (e.kind != 'span' || e.cat == 'frame' || e.cat == 'phase') continue;
      (by['${e.cat}/${e.name}'] ??= []).add(e.durUs);
    }
    final keys = by.keys.toList()..sort();
    return {for (final k in keys) k: _stats(by[k]!)};
  }

  static Map<String, Object?> _net(Iterable<PerfRecord> inRange) {
    final requests = [
      for (final e in inRange)
        if (e.kind == 'span' && e.cat == 'net') e,
    ];
    final byUrl = <String, List<PerfRecord>>{};
    var bytes = 0;
    final byKind = <String, int>{};
    for (final r in requests) {
      (byUrl['${r.name} ${r.args['url']}'] ??= []).add(r);
      bytes += int.tryParse('${r.args['bytes'] ?? 0}') ?? 0;
      final key = '${r.args['via'] ?? '?'} ${r.name}';
      byKind[key] = (byKind[key] ?? 0) + 1;
    }
    final repeats = [
      for (final MapEntry(:key, :value) in byUrl.entries)
        if (value.length > 1)
          {
            'request': key,
            'count': value.length,
            'min_gap_s': () {
              final starts = [for (final r in value) r.tsUs]..sort();
              var gap = 1 << 62;
              for (var i = 1; i < starts.length; i++) {
                gap = math.min(gap, starts[i] - starts[i - 1]);
              }
              return (gap / 1e5).round() / 10;
            }(),
          },
    ]..sort((a, b) => (b['count']! as int).compareTo(a['count']! as int));
    // Most requests in flight at once.
    final edges =
        <(int, int)>[
          for (final r in requests) ...[(r.tsUs, 1), (r.endUs, -1)],
        ]..sort(
          (a, b) => a.$1 != b.$1 ? a.$1.compareTo(b.$1) : a.$2.compareTo(b.$2),
        );
    var inFlight = 0, maxInFlight = 0;
    for (final (_, d) in edges) {
      inFlight += d;
      maxInFlight = math.max(maxInFlight, inFlight);
    }
    return {
      'requests': requests.length,
      'bytes': bytes,
      'max_in_flight': maxInFlight,
      'by_kind': byKind,
      'ms': _stats([for (final r in requests) r.durUs]),
      'repeated': repeats.take(20).toList(),
      'errors': requests.where((r) => r.args.containsKey('error')).length,
    };
  }

  /// Most spans of [cats] running at once (parallelism of decodes, say).
  static int _maxConcurrent(Iterable<PerfRecord> inRange, Set<String> names) {
    final edges =
        <(int, int)>[
          for (final e in inRange)
            if (e.kind == 'span' && names.contains('${e.cat}/${e.name}')) ...[
              (e.tsUs, 1),
              (e.endUs, -1),
            ],
        ]..sort(
          (a, b) => a.$1 != b.$1 ? a.$1.compareTo(b.$1) : a.$2.compareTo(b.$2),
        );
    var n = 0, most = 0;
    for (final (_, d) in edges) {
      n += d;
      most = math.max(most, n);
    }
    return most;
  }

  Map<String, Object?> toJson({String label = ''}) {
    final boot = bootUs ?? (events.isEmpty ? 0 : events.first.tsUs);
    final milestones = <String, double>{};
    for (final e in events) {
      if (e.cat == 'startup' && e.kind == 'instant') {
        milestones.putIfAbsent(e.name, () => _ms(e.tsUs - boot));
      }
    }
    final phases = [
      for (final p in events)
        if (p.kind == 'span' && p.cat == 'phase')
          () {
            final inRange = events.where(
              (e) => e.tsUs >= p.tsUs && e.tsUs < p.endUs,
            );
            return {
              'name': p.name,
              'ms': _ms(p.durUs),
              ...p.args,
              'frames': _frames(inRange),
              'samples': _samples(inRange),
              'net': _net(inRange),
              'spans': _spans(inRange),
              'max_parallel_decodes': _maxConcurrent(inRange, {
                'decode/parse_radar_file',
              }),
            };
          }(),
    ];
    return {
      'label': label,
      'recorded_at': DateTime.now().toUtc().toIso8601String(),
      'events': events.length,
      'dropped': dropped,
      'milestones_ms': milestones,
      'frames': _frames(events),
      'samples': _samples(events),
      'spans': _spans(events),
      'net': _net(events),
      'max_parallel_decodes': _maxConcurrent(events, {
        'decode/parse_radar_file',
      }),
      'max_parallel_syncs': _maxConcurrent(events, {'fetch/sync'}),
      'phases': phases,
    };
  }
}

/// `net` spans for the app's own HTTP requests (warnings, status, Level II
/// volumes, and the web's radar files).
class _TracedClient extends http.BaseClient {
  _TracedClient(this._inner);

  final http.Client _inner;

  @override
  Future<http.StreamedResponse> send(http.BaseRequest request) async {
    final span = Perf.begin('net', request.method, {
      'via': 'dart',
      'url': '${request.url}',
    });
    try {
      final response = await _inner.send(request);
      // Count the body as it is read: the span ends with the last byte.
      var bytes = 0;
      final stream = response.stream.transform(
        StreamTransformer<List<int>, List<int>>.fromHandlers(
          handleData: (chunk, sink) {
            bytes += chunk.length;
            sink.add(chunk);
          },
          handleDone: (sink) {
            span.end({'status': response.statusCode, 'bytes': bytes});
            sink.close();
          },
          handleError: (error, stack, sink) {
            span.end({'status': response.statusCode, 'error': '$error'});
            sink.addError(error, stack);
          },
        ),
      );
      return http.StreamedResponse(
        http.ByteStream(stream),
        response.statusCode,
        contentLength: response.contentLength,
        request: response.request,
        headers: response.headers,
        isRedirect: response.isRedirect,
        persistentConnection: response.persistentConnection,
        reasonPhrase: response.reasonPhrase,
      );
    } catch (error) {
      span.end({'error': '$error'});
      rethrow;
    }
  }

  @override
  void close() => _inner.close();
}
