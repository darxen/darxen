import 'dart:typed_data';

import 'browser_frame_store_stub.dart'
    if (dart.library.js_interop) 'browser_frame_store_web.dart'
    as platform;

/// Where the web live watcher ([WebLiveWatch]) keeps downloaded frames:
/// bytes by `webcache://` key.
///
/// On the web, [BrowserFrameStore.platform] is the browser's CacheStorage
/// (`darxen-level3-v1`), so frames survive a reload and show offline;
/// elsewhere, and where CacheStorage is unavailable, [MemoryFrameStore].
abstract interface class BrowserFrameStore {
  factory BrowserFrameStore.platform() => platform.platformFrameStore();

  /// Every key starting with [prefix].
  Future<List<String>> keys(String prefix);

  /// The bytes at [key]; `null` when absent.
  Future<Uint8List?> read(String key);

  Future<void> write(String key, Uint8List bytes);

  Future<void> delete(String key);
}

/// A [BrowserFrameStore] in memory: tests, and the fallback.
class MemoryFrameStore implements BrowserFrameStore {
  final entries = <String, Uint8List>{};

  /// Reads and writes, for tests.
  int reads = 0;
  int writes = 0;

  @override
  Future<List<String>> keys(String prefix) async => [
    for (final k in entries.keys)
      if (k.startsWith(prefix)) k,
  ];

  @override
  Future<Uint8List?> read(String key) async {
    reads++;
    return entries[key];
  }

  @override
  Future<void> write(String key, Uint8List bytes) async {
    writes++;
    entries[key] = bytes;
  }

  @override
  Future<void> delete(String key) async => entries.remove(key);
}
