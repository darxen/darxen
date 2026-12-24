import 'package:flutter/gestures.dart';
import 'package:flutter/widgets.dart';

/// Drag, pinch and trackpad gestures for a map, except with a mouse's Back
/// and Forward buttons.
///
/// A [GestureDetector]'s scale gesture takes any button, so holding Back
/// dragged the map, and letting go went back as well.
class PanZoomDetector extends StatelessWidget {
  const PanZoomDetector({
    super.key,
    required this.onStart,
    required this.onUpdate,
    required this.onEnd,
    required this.child,
  });

  final GestureScaleStartCallback onStart;
  final GestureScaleUpdateCallback onUpdate;
  final GestureScaleEndCallback onEnd;
  final Widget child;

  static bool _allowButtons(int buttons) =>
      buttons & (kBackMouseButton | kForwardMouseButton) == 0;

  @override
  Widget build(BuildContext context) => RawGestureDetector(
    behavior: HitTestBehavior.opaque,
    gestures: {
      ScaleGestureRecognizer:
          GestureRecognizerFactoryWithHandlers<ScaleGestureRecognizer>(
            () => ScaleGestureRecognizer(
              debugOwner: this,
              allowedButtonsFilter: _allowButtons,
            ),
            (recognizer) => recognizer
              ..onStart = onStart
              ..onUpdate = onUpdate
              ..onEnd = onEnd
              ..dragStartBehavior = DragStartBehavior.start
              ..gestureSettings = MediaQuery.maybeGestureSettingsOf(context),
          ),
    },
    child: child,
  );
}
