import 'package:material_ui/material_ui.dart';

import '../src/startup_controller.dart' show LocateResult;
import 'radar_info_overlay.dart' show kInfoBoxColor;

/// What the map's "My location" button shows and does. The phone app's home
/// provides it; without one (the car, a file) there is no button.
class MyLocationScope extends InheritedWidget {
  const MyLocationScope({
    super.key,
    required this.on,
    required this.locating,
    required this.onPressed,
    required super.child,
  });

  /// The location is shown, or permitted and opted in to.
  final bool on;

  /// A fix is being sought.
  final bool locating;
  final VoidCallback onPressed;

  static MyLocationScope? maybeOf(BuildContext context) =>
      context.dependOnInheritedWidgetOfExactType<MyLocationScope>();

  @override
  bool updateShouldNotify(MyLocationScope oldWidget) =>
      on != oldWidget.on ||
      locating != oldWidget.locating ||
      onPressed != oldWidget.onPressed;
}

/// A round button over the map: centres the location, or asks to turn it
/// on. Nothing without a [MyLocationScope].
class MyLocationButton extends StatelessWidget {
  const MyLocationButton({super.key});

  static const size = 48.0;

  @override
  Widget build(BuildContext context) {
    final scope = MyLocationScope.maybeOf(context);
    if (scope == null) return const SizedBox.shrink();
    final Widget icon = scope.locating
        ? const SizedBox.square(
            dimension: 20,
            child: CircularProgressIndicator(
              strokeWidth: 2,
              color: Colors.white,
            ),
          )
        : Icon(
            scope.on ? Icons.my_location : Icons.location_disabled,
            color: Colors.white,
            size: 24,
          );
    return Tooltip(
      message: 'My location (G)',
      child: Semantics(
        button: true,
        label: 'My location',
        excludeSemantics: true,
        child: Material(
          color: kInfoBoxColor,
          shape: const CircleBorder(),
          clipBehavior: Clip.antiAlias,
          child: InkWell(
            key: const Key('myLocation'),
            onTap: scope.locating ? null : scope.onPressed,
            child: SizedBox.square(
              dimension: size,
              child: Center(child: icon),
            ),
          ),
        ),
      ),
    );
  }
}

/// Which settings page a location message's action opens.
enum SettingsPage {
  /// The app's own page (permissions).
  app,

  /// The system's location settings.
  location,
}

/// Why there is no location, when only the user can change that: the
/// message for [result], and the settings page that fixes it (none on the
/// [web], where the browser decides). `null` when there is nothing to say: a
/// refused prompt is the user's answer, and the welcome card shows its own
/// message for a missing fix.
({String text, SettingsPage? settings})? locationMessage(
  LocateResult result, {
  required bool web,
  bool welcome = false,
}) => switch (result) {
  LocateResult.blocked when web => (
    text: 'Location is blocked for this site. Allow it from the address bar.',
    settings: null,
  ),
  LocateResult.blocked => (
    text: 'Location is off for Darxen. Turn it on in Settings.',
    settings: SettingsPage.app,
  ),
  LocateResult.servicesOff => (
    text: 'Location is turned off on this device.',
    settings: web ? null : SettingsPage.location,
  ),
  LocateResult.noFix when !welcome => (
    text: "Couldn't get your location.",
    settings: null,
  ),
  _ => null,
};
