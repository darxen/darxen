import 'dart:convert';
import 'dart:typed_data';

import 'package:clock/clock.dart';
import 'package:darxen/src/browser_frame_store.dart';
import 'package:darxen/src/rust/api/annotation.dart';
import 'package:darxen/src/rust/api/live.dart';
import 'package:darxen/src/rust/api/web_live.dart';
import 'package:darxen/src/web_live_watch.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:http/http.dart' as http;
import 'package:http/testing.dart';

const _dir = '/SL.us008001/DF.of/DC.radar/DS.p94r0/SI.ktbw/';
const _prefix = 'webcache://ktbw/DS.p94r0/';

/// The NWS ring for one directory: slot → (mtime, scan). Serves
/// `<dir>` as `seq,mtime` lines, newest first, and `sn.NNNN` as the text
/// `scan=<scan>`.
class FakeServer {
  final slots = <int, (int, int)>{};
  final requests = <Uri>[];
  bool offline = false;
  int status = 200;

  /// Slots that serve this instead of a product.
  final junk = <int, String>{};

  /// Scan `scan` written to slot `seq` at `mtime`.
  void put(int seq, int scan, {int? mtime}) =>
      slots[seq] = (mtime ?? scan + 60, scan);

  late final client = MockClient((request) async {
    requests.add(request.url);
    if (offline) throw http.ClientException('connection refused');
    final path = request.url.path.replaceFirst('/tgftp', '');
    if (path == _dir) {
      if (status != 200) return http.Response('', status);
      final newestFirst = slots.entries.toList()
        ..sort((a, b) => b.value.$1.compareTo(a.value.$1));
      return http.Response(
        newestFirst.map((e) => '${e.key},${e.value.$1}').join('\n'),
        200,
      );
    }
    final seq = int.parse(path.substring(_dir.length + 3));
    final slot = slots[seq];
    if (slot == null) return http.Response('', 301);
    if (junk[seq] case final body?) return http.Response(body, 200);
    return http.Response('scan=${slot.$2}', 200);
  });

  List<String> get downloads => [
    for (final u in requests)
      if (u.path.contains('sn.')) '${u.pathSegments.last}?${u.query}',
  ];
  int get listings => requests.where((u) => u.path.endsWith('/')).length;
}

/// The Rust side, in Dart: frames are `scan=<epoch>` text.
class FakeRust {
  final inRust = <String, Uint8List>{};

  /// The error state of each poll's delay: (consecutive errors, resumed).
  final delays = <(int, bool)>[];

  late final api = WebLiveApi(
    parseSource: (uri) => const LiveSourceSpec(
      site: 'KTBW',
      productLabel: 'N0Q',
      remoteDir: _dir,
      cachePrefix: _prefix,
      productCode: 94,
      hd: false,
    ),
    parseIndex: (body) => [
      for (final line in const LineSplitter().convert(body))
        RingSlotDto(
          seq: int.parse(line.split(',')[0]),
          mtimeEpoch: int.parse(line.split(',')[1]),
        ),
    ],
    inspect: (uri, seq, mtime, bytes) {
      final text = utf8.decode(bytes, allowMalformed: true);
      if (!text.startsWith('scan='))
        throw 'KTBW N0Q sn.$seq: not a usable product';
      final scan = int.parse(text.substring(5));
      return WebFrameMeta(
        path: '$_prefix${scan}_${mtime}_${seq.toString().padLeft(4, '0')}.sn',
        scanTimeEpoch: scan,
        mtimeEpoch: mtime,
        seq: seq,
        sizeBytes: bytes.length,
        vcp: 215,
        volumeScanNumber: 1,
        elevationNumber: 1,
      );
    },
    classify: (window) => [
      for (final f in window)
        LiveFrameInfo(
          path: f.path,
          scanTimeEpoch: f.scanTimeEpoch,
          seq: f.seq,
          cut: FrameCut.base,
          sailsIndex: 0,
        ),
    ],
    // Backfill at once, else every 5 minutes (as `PollSchedule` roughly does).
    nextDelaySecs: (now, window, errors, backfill, resumed) {
      delays.add((errors, resumed));
      return backfill ? 0 : 300;
    },
    putFrame: (path, bytes) => inRust[path] = bytes,
    retainFrames: (prefix, keep) =>
        inRust.removeWhere((p, _) => p.startsWith(prefix) && !keep.contains(p)),
  );
}

const t0 = 1795000000;

/// A stored frame, as the watcher names it.
String stored(int scan, int seq, {int? mtime}) =>
    '$_prefix${scan}_${mtime ?? scan + 60}_${seq.toString().padLeft(4, '0')}.sn';

Uint8List frame(int scan) => Uint8List.fromList(utf8.encode('scan=$scan'));

void main() {
  late FakeServer server;
  late FakeRust rust;
  late MemoryFrameStore store;
  late DateTime now;
  late List<LiveUpdate> updates;
  WebLiveWatch? watch;
  void Function()? onUpdate;

  setUp(() {
    server = FakeServer();
    rust = FakeRust();
    store = MemoryFrameStore();
    now = DateTime.fromMillisecondsSinceEpoch(t0 * 1000, isUtc: true);
    updates = [];
    onUpdate = null;
  });
  tearDown(() => watch?.stop());

  /// Starts a watch of `live://KTBW/N0Q` under the fake clock.
  void start({int frameCount = 12}) => withClock(Clock(() => now), () {
    final w = watch = WebLiveWatch(
      'live://KTBW/N0Q',
      frameCount: frameCount,
      client: server.client,
      store: store,
      api: rust.api,
      baseUrl: '/tgftp',
    );
    w.subscribe().listen((u) {
      onUpdate?.call();
      updates.add(u);
    });
  });

  Future<void> settle() async {
    for (var i = 0; i < 50; i++) {
      await pumpEventQueue();
    }
  }

  List<int> scans(LiveUpdate u) => [
    for (final f in u.frames) f.scanTimeEpoch.toInt(),
  ];

  test(
    'a reload shows the stored window at once, before the network',
    () async {
      for (final (i, scan) in [t0 - 600, t0 - 300].indexed) {
        store.entries[stored(scan, i + 1)] = frame(scan);
      }
      store.entries['$_prefix.last_check'] = Uint8List.fromList(
        '${t0 - 90}'.codeUnits,
      );
      server.offline = true;
      int? requestsAtFirstUpdate;
      onUpdate = () => requestsAtFirstUpdate ??= server.requests.length;
      start();
      await settle();
      final first = updates.first;
      expect(scans(first), [t0 - 600, t0 - 300]);
      expect(
        (first.newFrames, first.listedAtEpoch, first.offline),
        (0, t0 - 90, false),
      );
      expect(
        requestsAtFirstUpdate,
        0,
        reason: 'the cached window needs no request',
      );
      expect(rust.inRust.keys, [
        stored(t0 - 600, 1),
        stored(t0 - 300, 2),
      ], reason: 'decodable from Rust memory');
    },
  );

  test('lists the directory, then fetches the newest slot first, shown before the backfill', () async {
    for (var i = 0; i < 3; i++) {
      server.put(10 + i, t0 - 900 + 300 * i);
    }
    start(frameCount: 3);
    await settle();
    expect(server.requests.first.path, '/tgftp$_dir');
    expect(server.downloads, [
      'sn.0012?m=${t0 - 240}',
      'sn.0011?m=${t0 - 540}',
      'sn.0010?m=${t0 - 840}',
    ]);
    expect(updates.map(scans), [
      <int>[], // nothing stored
      [t0 - 300], // the newest, while the rest download
      [t0 - 900, t0 - 600, t0 - 300],
    ]);
    expect(updates[1].nextCheckEpoch, t0, reason: 'interim: still checking');
    final last = updates.last;
    expect(
      (last.newFrames, last.listedAtEpoch, last.nextCheckEpoch),
      (3, t0, t0 + 300),
    );
    expect((last.transport, last.offline, last.error), ('HTTPS', false, null));
    expect(
      store.entries.keys,
      containsAll([
        stored(t0 - 900, 10),
        stored(t0 - 600, 11),
        stored(t0 - 300, 12),
      ]),
    );
    expect(rust.inRust.length, 3);
  });

  test('a stored download of the listed slot is not fetched again', () async {
    server.put(10, t0 - 600);
    server.put(11, t0 - 300);
    store.entries[stored(t0 - 600, 10)] = frame(t0 - 600);
    store.entries[stored(t0 - 300, 11)] = frame(t0 - 300);
    start(frameCount: 2);
    await settle();
    expect(server.listings, 1);
    expect(server.downloads, isEmpty);
    expect(scans(updates.last), [t0 - 600, t0 - 300]);

    // Slot 10 is rewritten with a newer scan: a new mtime, so a new URL.
    server.put(10, t0, mtime: t0 + 60);
    now = now.add(const Duration(minutes: 5));
    withClock(Clock(() => now), () => watch!.pollNow());
    await settle();
    expect(server.downloads, ['sn.0010?m=${t0 + 60}']);
    expect(scans(updates.last), [t0 - 300, t0]);
  });

  test('a recent listing with enough stored frames skips the server', () async {
    store.entries[stored(t0 - 300, 11)] = frame(t0 - 300);
    store.entries['$_prefix.last_check'] = Uint8List.fromList(
      '${t0 - 20}'.codeUnits,
    );
    start(frameCount: 1);
    await settle();
    expect(server.requests, isEmpty);
    expect(updates.length, 2);
    expect(updates.last.listedAtEpoch, t0 - 20);
  });

  test(
    'a longer window backfills, 15 files a poll, and the store keeps 60',
    () async {
      for (var i = 0; i < 70; i++) {
        server.put(i, t0 - 300 * (70 - i));
      }
      start();
      await settle();
      expect(server.downloads.length, 12);
      expect(updates.last.frames.length, 12);

      withClock(Clock(() => now), () => watch!.setFrameCount(60));
      await settle();
      // 15, 15, 15, then the last 3: polls follow at once while each comes
      // back full.
      expect(server.downloads.length, 12 + 48);
      expect(server.listings, 5);
      expect(updates.last.frames.length, 60);
      expect(rust.inRust.length, 60);

      // Ten more scans: the store drops the ten oldest.
      for (var i = 70; i < 80; i++) {
        server.put(i, t0 + 300 * (i - 69));
      }
      now = now.add(const Duration(hours: 1));
      withClock(Clock(() => now), () => watch!.pollNow());
      await settle();
      final frames = store.entries.keys
          .where((k) => k.endsWith('.sn'))
          .toList();
      expect(frames.length, 60);
      expect(frames, isNot(contains(stored(t0 - 300 * 60, 10))));
      expect(updates.last.frames.length, 60);
      expect(scans(updates.last).last, t0 + 300 * 10);
    },
  );

  test('a grown window backfills past old stored scans', () async {
    // Scans from two days ago fill the store: enough for any window, but
    // none of them belong in it.
    const twoDays = 2 * 86400;
    for (var i = 0; i < 30; i++) {
      final scan = t0 - twoDays - 300 * (30 - i);
      store.entries[stored(scan, 200 + i)] = frame(scan);
    }
    for (var i = 0; i < 50; i++) {
      server.put(i, t0 - 300 * (50 - i));
    }
    start(frameCount: 4);
    await settle();
    expect(scans(updates.last), [for (var i = 4; i > 0; i--) t0 - 300 * i]);

    // Moments after that listing, growing the window lists again, and so
    // does each backfill poll: 15, 15, then the last 6.
    withClock(Clock(() => now), () => watch!.setFrameCount(40));
    await settle();
    expect(server.downloads.length, 4 + 36);
    expect(scans(updates.last), [for (var i = 40; i > 0; i--) t0 - 300 * i]);
  });

  test(
    'when the server is unreachable, the stored frames come back offline',
    () async {
      store.entries[stored(t0 - 600, 10)] = frame(t0 - 600);
      store.entries[stored(t0 - 300, 11)] = frame(t0 - 300);
      server.offline = true;
      start(frameCount: 2);
      await settle();
      final last = updates.last;
      expect(scans(last), [t0 - 600, t0 - 300]);
      expect(last.offline, isTrue);
      expect(last.error, contains('connection refused'));
      expect(last.listedAtEpoch, isNull);
    },
  );

  test('an empty directory with nothing stored says so', () async {
    server.status = 404;
    start();
    await settle();
    expect(updates.last.frames, isEmpty);
    expect(updates.last.noFrames, isTrue);
    expect(updates.last.error, contains('no frames available'));
  });

  test(
    'an invalid download is reported and skipped; stopping frees Rust memory',
    () async {
      server.put(10, t0 - 600);
      server.put(11, t0 - 300);
      server.junk[11] = '<html>oops</html>';
      start(frameCount: 2);
      await settle();
      expect(scans(updates.last), [t0 - 600]);
      expect(updates.last.error, contains('not a usable product'));
      expect(
        store.entries.keys,
        isNot(contains(stored(t0 - 300, 11))),
        reason: 'never stored',
      );
      expect(rust.inRust, isNotEmpty);
      watch!.stop();
      expect(rust.inRust, isEmpty);
    },
  );

  test(
    'pausing holds the polls; resuming catches up, at most every 20 s',
    () async {
      server.put(10, t0 - 300);
      start(frameCount: 1);
      await settle();
      final listed = server.listings;

      // Back moments after the last poll: no extra poll.
      void paused(bool p) => withClock(Clock(() => now), () {
        watch!.setPaused(p);
      });
      paused(true);
      paused(false);
      await settle();
      expect(server.listings, listed);

      // Back a minute later, offline: polls at once, errors counted afresh.
      paused(true);
      now = now.add(const Duration(minutes: 1));
      server.offline = true;
      final requests = server.requests.length;
      paused(false);
      await settle();
      expect(server.requests.length, greaterThan(requests));
      expect(updates.last.offline, isTrue);
      expect(rust.delays.last, (1, true), reason: 'the resume retry');
    },
  );
}
