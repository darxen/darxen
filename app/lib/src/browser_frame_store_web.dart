import 'dart:js_interop';
import 'dart:typed_data';

import 'package:web/web.dart' as web;

import 'browser_frame_store.dart';

/// The browser's CacheStorage, falling back to memory when it is missing
/// (an insecure origin) or refuses (private browsing, quota).
BrowserFrameStore platformFrameStore() => CacheStorageFrameStore();

/// Frames in the CacheStorage cache [cacheName], each as a response at a
/// same-origin URL made from its key: `webcache://ktbw/DS.p94r0/x.sn` is
/// stored at `<origin>/darxen-cache/ktbw/DS.p94r0/x.sn`. Nothing is ever
/// served from that path; the URL is only the cache key.
class CacheStorageFrameStore implements BrowserFrameStore {
  static const cacheName = 'darxen-level3-v1';
  static const _scheme = 'webcache://';
  static const _urlPath = '/darxen-cache/';

  final _memory = MemoryFrameStore();
  Future<web.Cache?>? _opened;

  Future<web.Cache?> get _cache => _opened ??= () async {
    try {
      return await web.window.caches.open(cacheName).toDart;
    } catch (_) {
      return null; // use _memory
    }
  }();

  String _url(String key) => Uri.base
      .resolve(
        _urlPath +
            (key.startsWith(_scheme) ? key.substring(_scheme.length) : key),
      )
      .toString();

  String? _key(String url) {
    final path = Uri.parse(url).path;
    return path.startsWith(_urlPath)
        ? _scheme + path.substring(_urlPath.length)
        : null;
  }

  @override
  Future<List<String>> keys(String prefix) async {
    final cache = await _cache;
    if (cache == null) return _memory.keys(prefix);
    final requests = (await cache.keys().toDart).toDart;
    return [
      for (final r in requests)
        if (_key(r.url) case final key? when key.startsWith(prefix)) key,
    ];
  }

  @override
  Future<Uint8List?> read(String key) async {
    final cache = await _cache;
    if (cache == null) return _memory.read(key);
    final response = await cache.match(_url(key).toJS).toDart;
    if (response == null) return null;
    return (await response.arrayBuffer().toDart).toDart.asUint8List();
  }

  @override
  Future<void> write(String key, Uint8List bytes) async {
    final cache = await _cache;
    if (cache == null) return _memory.write(key, bytes);
    try {
      await cache.put(_url(key).toJS, web.Response(bytes.toJS)).toDart;
    } catch (_) {
      await _memory.write(key, bytes); // over quota: keep it for this session
    }
  }

  @override
  Future<void> delete(String key) async {
    final cache = await _cache;
    await _memory.delete(key);
    if (cache != null) await cache.delete(_url(key).toJS).toDart;
  }
}
