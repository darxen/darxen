import 'package:material_ui/material_ui.dart';

/// First launch, over the national map: "Pick a radar to start", with
/// "Use my location" (only where location is supported), "Choose a radar",
/// and a hint to click a radar on the map. Dismissed only by a choice.
class WelcomeCard extends StatelessWidget {
  const WelcomeCard({
    super.key,
    required this.locationAvailable,
    required this.onUseLocation,
    required this.onChoose,
    this.locating = false,
    this.message,
  });

  final bool locationAvailable;
  final VoidCallback onUseLocation;
  final VoidCallback onChoose;

  /// A fix is being sought.
  final bool locating;

  /// Why location did not work: `Couldn't get your location`.
  final String? message;

  static const _text = Color(0xFFD0D4D8);
  static const _dim = Color(0xFF8A9198);

  @override
  Widget build(BuildContext context) {
    final message = this.message;
    return Center(
      child: Padding(
        padding: const EdgeInsets.all(16),
        child: ConstrainedBox(
          constraints: const BoxConstraints(maxWidth: 360),
          child: Material(
            key: const Key('welcomeCard'),
            color: const Color(0xF0181C20),
            elevation: 8,
            borderRadius: BorderRadius.circular(10),
            child: Padding(
              padding: const EdgeInsets.all(20),
              child: Column(
                mainAxisSize: MainAxisSize.min,
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  const Text(
                    'Pick a radar to start',
                    style: TextStyle(
                      color: _text,
                      fontSize: 18,
                      fontWeight: FontWeight.w600,
                    ),
                  ),
                  const SizedBox(height: 16),
                  if (locationAvailable) ...[
                    FilledButton.icon(
                      key: const Key('useMyLocation'),
                      onPressed: locating ? null : onUseLocation,
                      icon: locating
                          ? const SizedBox.square(
                              dimension: 16,
                              child: CircularProgressIndicator(strokeWidth: 2),
                            )
                          : const Icon(Icons.my_location),
                      label: const Text('Use my location'),
                    ),
                    const SizedBox(height: 8),
                  ],
                  OutlinedButton.icon(
                    key: const Key('chooseRadar'),
                    onPressed: onChoose,
                    icon: const Icon(Icons.search),
                    label: const Text('Choose a radar'),
                  ),
                  if (message != null) ...[
                    const SizedBox(height: 12),
                    Text(
                      message,
                      key: const Key('welcomeMessage'),
                      style: const TextStyle(color: Color(0xFFFFB36E)),
                    ),
                  ],
                  const SizedBox(height: 12),
                  const Text(
                    'or click any cyan radar on the map',
                    textAlign: TextAlign.center,
                    style: TextStyle(color: _dim, fontSize: 12.5),
                  ),
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }
}
