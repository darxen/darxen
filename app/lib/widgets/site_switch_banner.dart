import 'dart:async';

import 'package:material_ui/material_ui.dart';

const _text = Color(0xFFD0D4D8);
const _background = Color(0xF0182430);

/// Under the toolbar when the user chose their radar and is now much nearer
/// another: `You're near KJAX (35 km) · Switch · Not now`.
class SiteSwitchBanner extends StatelessWidget {
  const SiteSwitchBanner({
    super.key,
    required this.icao,
    required this.km,
    required this.onSwitch,
    required this.onDismiss,
  });

  final String icao;
  final double km;
  final VoidCallback onSwitch;
  final VoidCallback onDismiss;

  @override
  Widget build(BuildContext context) {
    return Material(
      key: const Key('siteSwitchBanner'),
      color: _background,
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 2),
        child: Row(
          children: [
            const Icon(Icons.near_me, size: 16, color: Color(0xFF4C9AFF)),
            const SizedBox(width: 8),
            Expanded(
              child: Text(
                "You're near $icao (${km.round()} km)",
                style: const TextStyle(color: _text),
              ),
            ),
            TextButton(
              key: const Key('bannerSwitch'),
              onPressed: onSwitch,
              child: const Text('Switch'),
            ),
            TextButton(
              key: const Key('bannerNotNow'),
              onPressed: onDismiss,
              child: const Text('Not now'),
            ),
          ],
        ),
      ),
    );
  }
}

/// A short-lived notice after an automatic switch: `Switched to KJAX, the
/// radar nearest you · Undo`. Hides itself after [showFor].
class AutoSwitchToast extends StatefulWidget {
  const AutoSwitchToast({
    super.key,
    required this.icao,
    required this.onUndo,
    required this.onTimeout,
    this.showFor = const Duration(seconds: 8),
  });

  final String icao;
  final VoidCallback onUndo;
  final VoidCallback onTimeout;
  final Duration showFor;

  @override
  State<AutoSwitchToast> createState() => _AutoSwitchToastState();
}

class _AutoSwitchToastState extends State<AutoSwitchToast> {
  Timer? _timer;

  @override
  void initState() {
    super.initState();
    _timer = Timer(widget.showFor, widget.onTimeout);
  }

  @override
  void dispose() {
    _timer?.cancel();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return Material(
      key: const Key('autoSwitchToast'),
      color: _background,
      elevation: 6,
      borderRadius: BorderRadius.circular(6),
      child: Padding(
        padding: const EdgeInsets.only(left: 14, right: 4),
        child: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            Text(
              'Switched to ${widget.icao}, the radar nearest you',
              style: const TextStyle(color: _text),
            ),
            TextButton(
              key: const Key('toastUndo'),
              onPressed: widget.onUndo,
              child: const Text('Undo'),
            ),
          ],
        ),
      ),
    );
  }
}
