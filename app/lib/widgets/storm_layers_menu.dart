import 'package:material_ui/material_ui.dart';

import '../src/storm_feed.dart';

const _onColor = Color(0xFFD0D4D8);
const _offColor = Color(0xFF6A7178);

/// What a [StormLayersMenu] item does.
enum _StormItem { all, tracks, hail, mesos, tvs }

/// The storm-cell overlay's switches, in the product toolbar: the whole
/// group (`K`), then tracks, hail, mesocyclones and TVSs. Takes no space
/// without a [StormScope] above, or at a TDWR (which publishes none).
class StormLayersMenu extends StatelessWidget {
  const StormLayersMenu({super.key});

  @override
  Widget build(BuildContext context) {
    final layer = StormScope.maybeOf(context);
    if (layer == null || !layer.available) return const SizedBox.shrink();
    final on = layer.visible;
    final l = layer.layers;
    return PopupMenuButton<_StormItem>(
      key: const Key('stormLayers'),
      tooltip: 'Storm cells (K)',
      icon: Icon(
        Icons.thunderstorm_outlined,
        size: 20,
        color: on ? _onColor : _offColor,
      ),
      onSelected: (item) => switch (item) {
        _StormItem.all => layer.toggle(),
        _StormItem.tracks => layer.layers = l.copyWith(tracks: !l.tracks),
        _StormItem.hail => layer.layers = l.copyWith(hail: !l.hail),
        _StormItem.mesos => layer.layers = l.copyWith(mesos: !l.mesos),
        _StormItem.tvs => layer.layers = l.copyWith(tvs: !l.tvs),
      },
      itemBuilder: (context) => [
        CheckedPopupMenuItem(
          value: _StormItem.all,
          checked: on,
          child: const Text('Storm cells (K)'),
        ),
        const PopupMenuDivider(),
        CheckedPopupMenuItem(
          value: _StormItem.tracks,
          checked: l.tracks,
          enabled: on,
          child: const Text('Tracks'),
        ),
        CheckedPopupMenuItem(
          value: _StormItem.hail,
          checked: l.hail,
          enabled: on,
          child: const Text('Hail'),
        ),
        CheckedPopupMenuItem(
          value: _StormItem.mesos,
          checked: l.mesos,
          enabled: on,
          child: const Text('Mesocyclones'),
        ),
        CheckedPopupMenuItem(
          value: _StormItem.tvs,
          checked: l.tvs,
          enabled: on,
          child: const Text('TVS'),
        ),
      ],
    );
  }
}
