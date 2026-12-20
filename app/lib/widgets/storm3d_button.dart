import 'package:material_ui/material_ui.dart';

import '../src/storm3d_feed.dart';

const _onColor = Color(0xFFD0D4D8);
const _offColor = Color(0xFF6A7178);

/// The 3D view's switch (`D`), in the product toolbar. Disabled, with its
/// reason, at a TDWR; takes no space without a [Storm3DScope] above or a
/// radar shown.
class Storm3DButton extends StatelessWidget {
  const Storm3DButton({super.key});

  @override
  Widget build(BuildContext context) {
    final layer = Storm3DScope.maybeOf(context);
    if (layer == null || layer.site == null) return const SizedBox.shrink();
    final reason = layer.unavailableReason;
    final on = layer.shown;
    return IconButton(
      key: const Key('storm3dButton'),
      tooltip: reason ?? (on ? '2D view (D)' : '3D view (D)'),
      isSelected: on,
      onPressed: reason == null ? layer.toggle : null,
      icon: Icon(
        Icons.view_in_ar_outlined,
        size: 20,
        color: on ? _onColor : _offColor,
      ),
    );
  }
}
