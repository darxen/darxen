import 'package:flutter/services.dart';

import '../src/rust/api/overlay.dart';
import '../src/perf.dart';

/// Process-wide cache of bundled shapefiles held in Rust.
///
/// Each asset crosses FFI once per run. Re-projecting for another scan or
/// radar site then sends only coordinates, instead of megabytes of map data.
/// Sources loaded from a non-default [AssetBundle] are not cached.
abstract final class MapSources {
  static final Map<String, Future<ShapefileSource>> _cache = {};

  /// A line or polygon layer (`.shp` only).
  static Future<ShapefileSource> lines(
    String shpAsset, {
    AssetBundle? bundle,
  }) => _get(shpAsset, null, bundle);

  /// A point layer with its attribute table.
  static Future<ShapefileSource> points(
    String shpAsset,
    String dbfAsset, {
    AssetBundle? bundle,
  }) => _get(shpAsset, dbfAsset, bundle);

  static Future<ShapefileSource> _get(
    String shp,
    String? dbf,
    AssetBundle? bundle,
  ) {
    if (bundle != null) return _load(bundle, shp, dbf);
    final key = '$shp|${dbf ?? ''}';
    return _cache.putIfAbsent(key, () {
      final future = _load(rootBundle, shp, dbf);
      // Let a failed load be retried rather than caching the error. Callers
      // still receive the error through `future`.
      future
          .then<void>((_) {}, onError: (Object error) => _cache.remove(key))
          .ignore();
      return future;
    });
  }

  static Future<ShapefileSource> _load(
    AssetBundle bundle,
    String shp,
    String? dbf,
  ) async {
    Uint8List bytes(ByteData d) =>
        d.buffer.asUint8List(d.offsetInBytes, d.lengthInBytes);
    final args = {'asset': shp};
    final (shpData, dbfData) = await Perf.span(
      'map',
      'asset_load',
      () async =>
          (await bundle.load(shp), dbf == null ? null : await bundle.load(dbf)),
      args,
    );
    final source = await Perf.span(
      'map',
      'shapefile_ffi',
      () => ShapefileSource.newInstance(
        shpBytes: bytes(shpData),
        dbfBytes: dbfData == null ? null : bytes(dbfData),
      ),
      args,
    );
    Perf.once('startup', 'map.first_asset_parsed', args);
    return source;
  }
}

/// Keeps a map layer that failed to load from being asked for again at once,
/// by every paint.
class RetryPause {
  static const pause = Duration(seconds: 5);

  final Stopwatch _since = Stopwatch();

  void failed() => _since
    ..reset()
    ..start();

  bool get hasFailed => _since.isRunning;

  bool get isWaiting => _since.isRunning && _since.elapsed < pause;
}
