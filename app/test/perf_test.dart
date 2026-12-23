import 'package:darxen/src/perf.dart';
import 'package:flutter_test/flutter_test.dart';

PerfRecord _span(
  String cat,
  String name,
  int ts,
  int dur, [
  Map<String, Object?> args = const {},
]) => PerfRecord(
  kind: 'span',
  cat: cat,
  name: name,
  tsUs: ts,
  durUs: dur,
  track: 'dart',
  args: args,
);

PerfRecord _frame(int ts, int buildUs, int rasterUs, int totalUs) => PerfRecord(
  kind: 'span',
  cat: 'frame',
  name: 'build',
  tsUs: ts,
  durUs: buildUs,
  track: 'ui',
  args: {
    'build_ms': buildUs / 1000,
    'raster_ms': rasterUs / 1000,
    'total_ms': totalUs / 1000,
    'vsync_us': ts,
  },
);

void main() {
  test('off by default: hooks record nothing and run their bodies', () {
    expect(Perf.enabled, isFalse);
    Perf.instant('startup', 'x');
    Perf.begin('decode', 'y').end();
    expect(Perf.syncSpan('a', 'b', () => 42), 42);
    expect(Perf.recent(0), isEmpty);
  });

  test('the summary: milestones, phases with frames and requests, repeats', () {
    const t0 = 1000000000;
    final events = [
      PerfRecord(
        kind: 'instant',
        cat: 'startup',
        name: 'main.start',
        tsUs: t0,
        track: 'dart',
      ),
      PerfRecord(
        kind: 'instant',
        cat: 'startup',
        name: 'radar.first_paint',
        tsUs: t0 + 950000,
        track: 'dart',
      ),
      _span('phase', 'pan_2d', t0 + 1000000, 1000000, {'steps': 3}),
      _frame(t0 + 1100000, 2000, 8000, 10000),
      _frame(t0 + 1116000, 3000, 18000, 20000),
      _frame(t0 + 1132000, 4000, 36000, 40000),
      _span('net', 'GET', t0 + 1200000, 100000, {
        'url': 'u1',
        'bytes': '10',
        'via': 'https',
      }),
      _span('net', 'GET', t0 + 1250000, 100000, {
        'url': 'u1',
        'bytes': '20',
        'via': 'https',
      }),
      _span('decode', 'parse_radar_file', t0 + 1300000, 50000),
      _span('decode', 'parse_radar_file', t0 + 1310000, 50000),
      // Outside the phase.
      _frame(t0 + 3000000, 1000, 0, 5000),
    ];
    final s = PerfSummary(events, bootUs: t0).toJson(label: 'unit');
    expect(s['label'], 'unit');
    expect(s['milestones_ms'], {'main.start': 0, 'radar.first_paint': 950});
    final phase = (s['phases']! as List).single as Map;
    expect(phase['name'], 'pan_2d');
    expect(phase['steps'], 3);
    final frames = phase['frames'] as Map;
    expect(frames['count'], 3);
    expect(frames['over_16ms'], 2);
    expect(frames['over_33ms'], 1);
    expect((frames['total_ms'] as Map)['max'], 40);
    expect((frames['interval_ms'] as Map)['p50'], 16);
    final net = phase['net'] as Map;
    expect(net['requests'], 2);
    expect(net['bytes'], 30);
    expect(net['max_in_flight'], 2);
    expect((net['repeated'] as List).single, {
      'request': 'GET u1',
      'count': 2,
      'min_gap_s': 0.1,
    });
    expect(phase['max_parallel_decodes'], 2);
    expect((s['frames']! as Map)['count'], 4);
  });
}
