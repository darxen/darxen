import 'package:flutter/widgets.dart';

import 'overlay_painter.dart' show OverlayStyle;
import 'radar_viewport.dart';
import 'site_layer.dart';

/// The geographic centre of the contiguous US: the national map's centre.
const nationalMapCenter = (39.5, -98.35);

/// How much of the country the national map spans at first, km across.
const nationalMapKmAcross = 4800.0;

/// The map with no radar loaded: the usual map layers, cities and radar
/// pips around [nationalMapCenter], zoomed so [nationalMapKmAcross] spans
/// the width; pan and zoom as on a radar. Clicking a pip selects that radar
/// (through the [SitePickerScope] above). [children] are drawn over it: the
/// welcome card, the switch status.
class NationalMapView extends StatelessWidget {
  const NationalMapView({
    super.key,
    required this.controller,
    this.children = const [],
    this.siteLookup = const FfiSiteLookup(),
    this.overlays = standardMapOverlays,
  });

  /// The view, read when a radar opens to carry it over
  /// ([MapViewHandoff]).
  final TransformationController controller;
  final List<Widget> children;
  final SiteLookup siteLookup;
  final List<OverlayStyle> overlays;

  /// The handoff for a radar opening from [controller]'s view.
  static MapViewHandoff handoffFrom(
    TransformationController controller, {
    Size? size,
    bool fit = false,
  }) => MapViewHandoff(
    center: nationalMapCenter,
    view: controller.value.clone(),
    viewRangeKm: 460,
    size: size,
    fit: fit,
  );

  @override
  Widget build(BuildContext context) {
    return Stack(
      fit: StackFit.expand,
      children: [
        RadarViewport(
          key: const Key('nationalMap'),
          filePath: null,
          mapCenter: nationalMapCenter,
          initialKmAcross: nationalMapKmAcross,
          controller: controller,
          siteLookup: siteLookup,
          overlays: overlays,
        ),
        ...children,
      ],
    );
  }
}
