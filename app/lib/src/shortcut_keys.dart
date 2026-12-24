import 'package:flutter/services.dart';

/// Ctrl, Alt or Cmd is down, so a key belongs to the browser or the system
/// (Ctrl+L and Alt+D go to the address bar), not to a one-letter shortcut.
bool get isChordPressed {
  final keyboard = HardwareKeyboard.instance;
  return keyboard.isControlPressed ||
      keyboard.isAltPressed ||
      keyboard.isMetaPressed;
}
