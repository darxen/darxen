import 'dart:async';
import 'dart:convert';
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart'
    show PlatformInt64Util;
import 'package:http/http.dart' as http;

import 'perf.dart';

import '../widgets/radar_view.dart';
import 'rust/api/volume.dart' as rust;

/// What the 3D view shows: the echo tops as columns (one Level III product
/// a volume), or the reflectivity volume from Level II (a 6–20 MB download
/// a volume, the newest only) as a see-through cloud or as surfaces at
/// chosen levels ([storm3dSurfaceDbz]).
enum Storm3DMode {
  echoTops,
  reflectivity,
  surfaces;

  /// Whether this mode draws the Level II volume.
  bool get usesVolume => this != echoTops;
}

/// The reflectivities the surfaces can be drawn at, dBZ, lowest first.
const storm3dSurfaceDbz = [30, 45, 60];

/// The mode until one is chosen: the volume on the desktop and the web,
/// the echo tops on the phone, which downloads far less.
Storm3DMode defaultStorm3DMode() =>
    !kIsWeb &&
        (defaultTargetPlatform == TargetPlatform.android ||
            defaultTargetPlatform == TargetPlatform.iOS)
    ? Storm3DMode.echoTops
    : Storm3DMode.reflectivity;

/// The bucket, or `DARXEN_AWS_L2_BASE` when set (a local test server).
const level2BaseOverride = String.fromEnvironment('DARXEN_AWS_L2_BASE');

/// One Level II volume in the bucket.
typedef Level2Key = ({String key, String url, int scanEpoch});

/// Finding, downloading and resampling Level II volumes: the bucket and
/// the bridge in the app, fakes in tests.
abstract class Level2Api {
  /// The listings that find [site]'s newest volume at [now], in order
  /// (today's after [after], then yesterday's).
  List<String> listUrls(String site, DateTime now, String? after);

  /// The newest volume in a listing that started by [now], if any.
  Level2Key? newest(String xml, String site, DateTime now);

  /// The body of a GET of [url]; throws on any status but 200.
  Future<Uint8List> get(String url);

  /// Decodes a volume and resamples it into the 3D grid.
  Future<Level2Build> build(Uint8List bytes);
}

/// A vertical cut through a volume's grid from (`ax`, `ay`) to (`bx`,
/// `by`), km east and north of the radar.
typedef CrossSectioner = rust.CrossSectionDto Function(
  double ax,
  double ay,
  double bx,
  double by,
);

/// A built volume: the grid for the GPU, the cuts through it (none in some
/// tests), and how to release what holds them.
typedef Level2Build = ({
  rust.VolumeGridDto grid,
  CrossSectioner? section,
  VoidCallback? release,
});

/// [Level2Api] over the AWS bucket (`DARXEN_AWS_L2_BASE` overrides it) and
/// the Rust decoder. Rust downloads too, off the UI isolate; on the web, or
/// given a [http.Client], that does.
class BucketLevel2Api implements Level2Api {
  BucketLevel2Api({http.Client? client, String? base})
    : _client = client ?? (kIsWeb ? Perf.httpClient() : null),
      _base = base ?? (level2BaseOverride.isEmpty ? null : level2BaseOverride);

  final http.Client? _client;
  final String? _base;

  static int _epoch(DateTime t) => t.millisecondsSinceEpoch ~/ 1000;

  @override
  List<String> listUrls(String site, DateTime now, String? after) =>
      rust.level2ListUrls(
        site: site,
        nowEpoch: PlatformInt64Util.from(_epoch(now)),
        after: after,
        base: _base,
      );

  @override
  Level2Key? newest(String xml, String site, DateTime now) {
    final k = rust.level2Newest(
      xml: xml,
      site: site,
      nowEpoch: PlatformInt64Util.from(_epoch(now)),
      base: _base,
    );
    return k == null
        ? null
        : (key: k.key, url: k.url, scanEpoch: k.scanEpoch.toInt());
  }

  @override
  Future<Uint8List> get(String url) async {
    final client = _client;
    if (client == null) return rust.level2Get(url: url);
    final response = await client.get(Uri.parse(url));
    if (response.statusCode != 200) {
      throw http.ClientException('HTTP ${response.statusCode}', Uri.parse(url));
    }
    return response.bodyBytes;
  }

  @override
  Future<Level2Build> build(Uint8List bytes) async {
    final built = await Perf.span(
      'volume',
      'build_ffi',
      () => rust.buildVolume(bytes: bytes),
      {'bytes': bytes.length},
    );
    final grid = built.grid;
    return (
      grid: built.dto,
      section: (double ax, double ay, double bx, double by) =>
          grid.crossSection(ax: ax, ay: ay, bx: bx, by: by),
      release: grid.dispose,
    );
  }
}

/// [Level2Api] in an archive replay: the event's own volumes
/// (`darxen-archive fetch --level2`), read from disk, the newest by the
/// replay's clock. An event without them, or before its first, falls back
/// to the bucket, which keeps the event's days too.
class ReplayLevel2Api extends BucketLevel2Api {
  ReplayLevel2Api({super.client, super.base});

  /// A listing that stands for the archive itself: [newest] reads the disk.
  static const _archive = 'archive:';

  rust.Level2VolumeKey? _onDisk(String site, DateTime now) =>
      rust.level2ReplayNewest(
        site: site,
        nowEpoch: PlatformInt64Util.from(BucketLevel2Api._epoch(now)),
      );

  @override
  List<String> listUrls(String site, DateTime now, String? after) =>
      _onDisk(site, now) != null
      ? [_archive]
      : super.listUrls(site, now, after);

  @override
  Level2Key? newest(String xml, String site, DateTime now) {
    if (xml != _archive) return super.newest(xml, site, now);
    final k = _onDisk(site, now);
    return k == null
        ? null
        : (key: k.key, url: k.url, scanEpoch: k.scanEpoch.toInt());
  }

  @override
  Future<Uint8List> get(String url) async {
    if (url == _archive) return utf8.encode(_archive);
    if (url.startsWith('/')) return rust.level2ReadFile(path: url);
    return super.get(url);
  }
}

/// The text of a listing GET.
Future<String> getText(Level2Api api, String url) async =>
    utf8.decode(await api.get(url), allowMalformed: true);

/// A volume's grid, uploaded: the atlas (see [rust.VolumeGridDto]) and its
/// reflectivity palette.
class Storm3DVolume {
  Storm3DVolume._(
    this.grid,
    this.atlas,
    this.palette,
    this.section,
    this._release,
  );

  final rust.VolumeGridDto grid;
  final ui.Image atlas;
  final ui.Image palette;

  /// Cuts through the grid; `null` when it isn't kept.
  final CrossSectioner? section;
  final VoidCallback? _release;

  /// The volume's start, Unix seconds.
  int get scanEpoch => grid.scanEpoch.toInt();

  /// The grid's height, km, up to its highest echo.
  double get echoTopKm => grid.echoLevels * grid.levelKm;

  /// Uploads [built]; on failure, releases it.
  static Future<Storm3DVolume> create(Level2Build built) async {
    final grid = built.grid;
    final ui.Image atlas;
    try {
      atlas = await RadarSweepResource.imageFromRgba(
        grid.atlasRgba,
        grid.atlasWidth,
        grid.atlasHeight,
      );
    } catch (_) {
      built.release?.call();
      rethrow;
    }
    try {
      final palette = await RadarSweepResource.imageFromRgba(
        grid.paletteRgba,
        256,
        2,
      );
      grid.atlasRgba = Uint8List(0); // the GPU's now
      return Storm3DVolume._(
        grid,
        atlas,
        palette,
        built.section,
        built.release,
      );
    } catch (_) {
      atlas.dispose();
      built.release?.call();
      rethrow;
    }
  }

  void dispose() {
    atlas.dispose();
    palette.dispose();
    _release?.call();
  }
}
