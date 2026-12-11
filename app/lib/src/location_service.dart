import 'dart:async';

import 'package:geolocator/geolocator.dart';

/// Whether the app may and can get a location fix. "No location" is a
/// normal path: every status but [granted] is handled quietly.
enum LocationStatus {
  /// No implementation on this platform, or web without a secure context.
  /// (Linux reads as [granted]: GeoClue answers each request, or gives no fix.)
  unsupported,

  /// The device's location services are off.
  servicesOff,

  /// Not granted yet; [LocationService.request] may ask.
  denied,

  /// Refused for good: only the system settings can change it.
  deniedForever,
  granted,
}

/// A location fix: city-level accuracy is all the app needs.
class Fix {
  const Fix({
    required this.lat,
    required this.lon,
    this.accuracyM = 0,
    this.time,
  });

  final double lat;
  final double lon;

  /// Radius of uncertainty, metres (0 when unknown).
  final double accuracyM;
  final DateTime? time;

  @override
  String toString() => 'Fix($lat, $lon ±${accuracyM.round()} m)';
}

/// Where the user is: [GeolocatorLocationService] in the app, a fake in
/// tests. Only [request] may show the operating system's prompt.
abstract interface class LocationService {
  /// The permission state, without prompting.
  Future<LocationStatus> status();

  /// Asks for permission (the OS prompt) when it can still be granted.
  Future<LocationStatus> request();

  /// The device's cached fix, if any: instant, possibly stale.
  Future<Fix?> lastKnown();

  /// A fresh low-accuracy fix, or `null` after [fixTimeout].
  Future<Fix?> current();

  /// Opens the app's page in the system settings, where a lasting refusal
  /// can be undone.
  Future<void> openAppSettings();

  /// Opens the system's location settings, to turn location services on.
  Future<void> openLocationSettings();
}

/// How long [LocationService.current] waits for a fix.
const fixTimeout = Duration(seconds: 10);

/// [LocationService] over `geolocator` (GeoClue on Linux, the platform
/// services elsewhere). Platform failures read as [LocationStatus.unsupported]
/// or no fix.
class GeolocatorLocationService implements LocationService {
  const GeolocatorLocationService();

  static LocationStatus _of(LocationPermission p) => switch (p) {
    LocationPermission.always ||
    LocationPermission.whileInUse => LocationStatus.granted,
    LocationPermission.denied => LocationStatus.denied,
    LocationPermission.deniedForever => LocationStatus.deniedForever,
    // Linux: no permission API; GeoClue (and its desktop agent, which may
    // ask) decides on each request, and a refusal reads as no fix.
    LocationPermission.unableToDetermine => LocationStatus.granted,
  };

  @override
  Future<LocationStatus> status() async {
    try {
      if (!await Geolocator.isLocationServiceEnabled())
        return LocationStatus.servicesOff;
      return _of(await Geolocator.checkPermission());
    } catch (_) {
      return LocationStatus.unsupported;
    }
  }

  @override
  Future<LocationStatus> request() async {
    try {
      if (!await Geolocator.isLocationServiceEnabled())
        return LocationStatus.servicesOff;
      final now = await Geolocator.checkPermission();
      if (now == LocationPermission.denied)
        return _of(await Geolocator.requestPermission());
      return _of(now);
    } catch (_) {
      return LocationStatus.unsupported;
    }
  }

  static Fix _fix(Position p) => Fix(
    lat: p.latitude,
    lon: p.longitude,
    accuracyM: p.accuracy,
    time: p.timestamp,
  );

  @override
  Future<Fix?> lastKnown() async {
    try {
      final p = await Geolocator.getLastKnownPosition();
      return p == null ? null : _fix(p);
    } catch (_) {
      return null; // not supported on every platform (web, Linux)
    }
  }

  @override
  Future<Fix?> current() async {
    try {
      final p = await Geolocator.getCurrentPosition(
        locationSettings: const LocationSettings(
          accuracy: LocationAccuracy.low,
          timeLimit: fixTimeout,
        ),
      ).timeout(fixTimeout + const Duration(seconds: 1));
      return _fix(p);
    } catch (_) {
      return null;
    }
  }

  @override
  Future<void> openAppSettings() async {
    try {
      await Geolocator.openAppSettings();
    } catch (_) {}
  }

  @override
  Future<void> openLocationSettings() async {
    try {
      await Geolocator.openLocationSettings();
    } catch (_) {}
  }
}
