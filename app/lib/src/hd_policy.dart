import 'package:flutter/foundation.dart';

/// Where super-resolution (HD) radar is offered, and whether it starts on.
///
/// HD is ¼ km detail at about six times the data of the standard products,
/// so it starts on where data is cheap (desktop, the web) and off on the
/// phone. The car has no HD control of its own: it reads the phone app's
/// saved choice (`v1.hd`, in the preferences both share).
@immutable
class HdPolicy {
  const HdPolicy({
    required this.available,
    required this.defaultOn,
    this.hasControl = true,
  });

  /// No HD at all.
  static const none = HdPolicy(available: false, defaultOn: false);

  /// Linux, Windows and macOS: on.
  static const desktop = HdPolicy(available: true, defaultOn: true);

  /// The web app: on.
  static const web = HdPolicy(available: true, defaultOn: true);

  /// Android and iOS: off until switched on.
  static const phone = HdPolicy(available: true, defaultOn: false);

  /// The car display: the phone's choice, with no control.
  static const car = HdPolicy(
    available: true,
    defaultOn: false,
    hasControl: false,
  );

  /// The policy for the app running here.
  static HdPolicy forPlatform({bool web = kIsWeb, TargetPlatform? platform}) {
    if (web) return HdPolicy.web;
    return switch (platform ?? defaultTargetPlatform) {
      TargetPlatform.android || TargetPlatform.iOS => phone,
      _ => desktop,
    };
  }

  /// Whether HD can be shown at all.
  final bool available;

  /// Whether HD is on before the user has chosen.
  final bool defaultOn;

  /// Whether this app shows the HD switch (the toolbar chip, `H`).
  final bool hasControl;

  /// Whether HD is on, given the saved choice ([saved] `null` for none).
  bool isOn(bool? saved) => available && (saved ?? defaultOn);
}
