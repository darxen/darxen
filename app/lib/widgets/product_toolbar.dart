import 'dart:math' as math;

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../src/app_navigation.dart';
import '../src/rust/api/products.dart';
import '../src/shortcut_keys.dart';
import '../src/storm3d_feed.dart';
import 'about_page.dart';
import 'loop_control_bar.dart'
    show SystemBarBackdrop, kLoopBarColor, kLoopBarDivider;
import 'radar_source_controller.dart';
import 'storm3d_button.dart';
import 'storm_layers_menu.dart';

const kProductBarHeight = 44.0;

/// The toolbar's height at [textScaler]: [kProductBarHeight], or taller
/// with large system text, so a label and its 12 dp above and below fit.
double productBarHeight(TextScaler textScaler) => math.max(
  kProductBarHeight,
  textScaler.scale(_labelStyle.fontSize!) * 1.4 + 24,
);

/// Below this width the toolbar is two dropdowns: product and tilt. The
/// chips, the More and Tilt menus and the storm layers need about 560 dp,
/// so a 7" tablet in portrait (600 dp) gets the dropdowns too.
const kProductBarCompactWidth = 640.0;

/// The three everyday products: always a chip.
const quickFamilies = [
  Family.reflectivity,
  Family.velocity,
  Family.stormRelativeVelocity,
];

/// The "More" menu: groups, in order, with a line on what each shows.
const moreProductGroups = <(String, List<Family>)>[
  (
    'Dual-pol',
    [
      Family.differentialReflectivity,
      Family.correlationCoefficient,
      Family.specificDifferentialPhase,
      Family.hydrometeorClass,
    ],
  ),
  ('Doppler', [Family.spectrumWidth]),
  (
    'Whole volume',
    [
      Family.compositeReflectivity,
      Family.layerReflectivity,
      Family.echoTops,
      Family.vil,
    ],
  ),
  ('Precipitation', [Family.precipitationRate, Family.precipitation]),
];

/// Chip labels where the display name is too long.
const _chipLabels = {Family.stormRelativeVelocity: 'Storm-relative'};

/// One line on what each less familiar product shows.
const productDescriptions = {
  Family.differentialReflectivity:
      'ZDR: drop shape; large drops read high, hail and tumbling ice near zero',
  Family.correlationCoefficient:
      'CC: how alike the targets are; low values can mean debris or hail',
  Family.specificDifferentialPhase:
      'KDP: liquid water along the beam; high in heavy rain',
  Family.hydrometeorClass:
      "HCA: the radar's best guess at what it sees: rain, hail, snow, birds…",
  Family.spectrumWidth:
      'SW: how varied the motion is in each bin; high in turbulence and shear',
  Family.compositeReflectivity: 'CR: the strongest echo in any tilt: shows storms the lowest tilt overshoots',
  Family.layerReflectivity:
      'LRM: the strongest echo in a low, mid or high layer of the atmosphere',
  Family.echoTops:
      'ET: how high the echoes reach: tall tops mean strong updrafts',
  Family.vil: 'VIL: the water and ice in the column: high values mean heavy rain or hail',
  Family.precipitationRate:
      "How hard it's raining or snowing now, as melted inches per hour",
  Family.precipitation:
      'Rain and melted snow over the period, estimated by the radar',
};

const _textColor = Color(0xFFD0D4D8);
const _dimColor = Color(0xFF6A7178);
const _accent = Color(0xFF3D7BD9);
const _labelStyle = TextStyle(fontSize: 12.5, color: _textColor);

String _networkName(RadarSourceController c) =>
    c.selectedIsTdwr ? 'TDWR' : 'WSR-88D';

/// The product toolbar, docked above the map: chips for the quick products,
/// a [MoreProductsMenu], and a [TiltMenu]. Families the site's network lacks
/// are disabled. Below [kProductBarCompactWidth] it is two dropdowns.
///
/// With [onChooseRadar], it starts with the radar chip (`KTBW ▾`), and
/// before any radar is shown (the national map) it shows that chip and the
/// quick products disabled. Otherwise it takes no space while no live site
/// is shown (a file or `mock://`).
class ProductToolbar extends StatelessWidget {
  const ProductToolbar({
    super.key,
    required this.controller,
    this.onChooseRadar,
    this.hdControl = false,
  });

  final RadarSourceController controller;

  /// Opens the radar chooser (`/`).
  final VoidCallback? onChooseRadar;

  /// Shows the HD switch ([HdChip], or an item in the compact
  /// [ProductMenu], where a chip would crowd the product's name).
  final bool hdControl;

  /// Docked at the top: its colour runs up under the status bar
  /// ([SystemBarBackdrop]), even with nothing in it.
  @override
  Widget build(BuildContext context) =>
      SystemBarBackdrop(top: true, child: _bar(context));

  Widget _bar(BuildContext context) {
    return ListenableBuilder(
      listenable: controller,
      builder: (context, _) {
        final selected = controller.selectedProduct;
        final choose = onChooseRadar;
        if (selected == null && choose == null) return const SizedBox.shrink();
        final radarChip = choose == null
            ? null
            : RadarChip(
                label: '${controller.selectedSite ?? 'Choose radar'} ▾',
                onTap: choose,
              );
        if (selected == null) {
          // Nothing shown yet: the radar chip, and the products disabled.
          return Material(
            color: kLoopBarColor,
            shape: const Border(bottom: BorderSide(color: kLoopBarDivider)),
            child: SizedBox(
              height: productBarHeight(MediaQuery.textScalerOf(context)),
              child: Row(
                children: [
                  ?radarChip,
                  // The chips scroll on a narrow phone; the menu stays.
                  Expanded(
                    child: SingleChildScrollView(
                      scrollDirection: Axis.horizontal,
                      child: Row(
                        children: [
                          for (final family in quickFamilies)
                            ProductChip(
                              key: ValueKey('chip-${family.name}'),
                              label:
                                  _chipLabels[family] ??
                                  controller.familyName(family),
                              selected: false,
                              enabled: false,
                              tooltip: 'Choose a radar first',
                              onTap: () {},
                            ),
                        ],
                      ),
                    ),
                  ),
                  const AppMenu(),
                ],
              ),
            ),
          );
        }
        return Material(
          color: kLoopBarColor,
          shape: const Border(bottom: BorderSide(color: kLoopBarDivider)),
          child: SizedBox(
            height: productBarHeight(MediaQuery.textScalerOf(context)),
            child: LayoutBuilder(
              builder: (context, constraints) {
                if (constraints.maxWidth < kProductBarCompactWidth) {
                  return Row(
                    children: [
                      ?radarChip,
                      // A long product name ("Storm-relative velocity")
                      // ellipsizes on a narrow phone. All the spare width
                      // is the product's (not shared with a Spacer), so
                      // with large text it still shows.
                      Expanded(
                        child: Row(
                          children: [
                            Flexible(
                              child: ProductMenu(
                                controller: controller,
                                hdControl: hdControl,
                              ),
                            ),
                            TiltMenu(controller: controller),
                          ],
                        ),
                      ),
                      const StormLayersMenu(),
                      // No room for the 3D button beside the menus.
                      const AppMenu(storm3d: true),
                    ],
                  );
                }
                final extra = quickFamilies.contains(selected.family)
                    ? null
                    : selected.family;
                return Row(
                  children: [
                    ?radarChip,
                    // The chips and More, left; the rest of the space is
                    // the chips' (not shared with a Spacer), so they
                    // scroll only when they really don't fit, as with
                    // large text. The menus stay put.
                    Expanded(
                      child: Row(
                        children: [
                          Flexible(
                            child: SingleChildScrollView(
                              scrollDirection: Axis.horizontal,
                              padding: const EdgeInsets.only(left: 6),
                              child: Row(
                                children: [
                                  for (final family in quickFamilies)
                                    _familyChip(family, selected.family),
                                  if (extra != null)
                                    _familyChip(extra, selected.family),
                                ],
                              ),
                            ),
                          ),
                          MoreProductsMenu(controller: controller),
                        ],
                      ),
                    ),
                    TiltMenu(controller: controller),
                    if (hdControl) HdChip(controller: controller),
                    SmoothChip(controller: controller),
                    const Storm3DButton(),
                    const StormLayersMenu(),
                    const AppMenu(),
                    const SizedBox(width: 6),
                  ],
                );
              },
            ),
          ),
        );
      },
    );
  }

  Widget _familyChip(Family family, Family selected) {
    final enabled = controller.offers(family);
    return ProductChip(
      key: ValueKey('chip-${family.name}'),
      label: _chipLabels[family] ?? controller.familyName(family),
      selected: family == selected,
      enabled: enabled,
      tooltip: enabled
          ? '${controller.familyName(family)} (${Family.values.indexOf(family) + 1})'
          : 'Not available from ${_networkName(controller)} sites',
      onTap: () => controller.selectProduct(family),
    );
  }
}

/// What an [AppMenu] item does.
enum _AppItem { view3d, copyLink, about }

/// The toolbar's overflow menu, last on the bar: Copy link and About Darxen.
class AppMenu extends StatelessWidget {
  const AppMenu({super.key, this.storm3d = false});

  /// Whether the menu holds the 3D view's switch (the compact toolbar,
  /// which has no room for [Storm3DButton]).
  final bool storm3d;

  @override
  Widget build(BuildContext context) {
    final layer = storm3d ? Storm3DScope.maybeOf(context) : null;
    return PopupMenuButton<_AppItem>(
      key: const Key('appMenu'),
      tooltip: 'Menu',
      icon: const Icon(Icons.more_vert, size: 20, color: _textColor),
      onSelected: (item) => switch (item) {
        _AppItem.view3d => layer?.toggle(),
        _AppItem.copyLink => _copyLink(context),
        _AppItem.about => openAbout(context),
      },
      itemBuilder: (context) => [
        if (layer != null && layer.site != null)
          CheckedPopupMenuItem(
            key: const Key('storm3dMenuItem'),
            value: _AppItem.view3d,
            checked: layer.shown,
            enabled: layer.unavailableReason == null,
            child: Text(layer.unavailableReason ?? '3D view'),
          ),
        if (AppNavigation.maybeOf(context)?.link != null)
          const PopupMenuItem(
            key: Key('copyLink'),
            value: _AppItem.copyLink,
            child: Text('Copy link'),
          ),
        const PopupMenuItem(value: _AppItem.about, child: Text('About Darxen')),
      ],
    );
  }
}

/// Copies the web app's address for the radar and product shown.
Future<void> _copyLink(BuildContext context) async {
  final link = AppNavigation.maybeOf(context)?.link;
  if (link == null) return;
  final messenger = ScaffoldMessenger.maybeOf(context);
  String said;
  try {
    await Clipboard.setData(ClipboardData(text: '${link.toLink()}'));
    said = 'Link copied';
  } on PlatformException {
    said = "Couldn't copy the link"; // the browser refused
  }
  messenger
    ?..hideCurrentSnackBar()
    ..showSnackBar(
      SnackBar(
        key: const Key('linkCopied'),
        content: Text(said),
        duration: const Duration(seconds: 2),
      ),
    );
}

/// The screen under a [toolbar] docked at the top: an optional [banner]
/// below it, then [body] filling the rest. The toolbar takes the status
/// bar's inset (it paints under it, [SystemBarBackdrop]), so the banner
/// and body lay out without it; the banner keeps clear of side insets.
class ToolbarLayout extends StatelessWidget {
  const ToolbarLayout({
    super.key,
    required this.toolbar,
    this.banner,
    required this.body,
  });

  final Widget toolbar;
  final Widget? banner;
  final Widget body;

  @override
  Widget build(BuildContext context) {
    Widget below(Widget child) => MediaQuery.removePadding(
      context: context,
      removeTop: true,
      child: child,
    );
    final banner = this.banner;
    return Column(
      children: [
        toolbar,
        if (banner != null)
          below(SafeArea(top: false, bottom: false, child: banner)),
        Expanded(child: below(body)),
      ],
    );
  }
}

/// The radar chip: the site shown (`KTBW ▾`), opening the chooser.
class RadarChip extends StatelessWidget {
  const RadarChip({super.key, required this.label, required this.onTap});

  final String label;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    return Tooltip(
      message: 'Choose radar (/)',
      child: InkWell(
        key: const Key('radarChip'),
        onTap: onTap,
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 12),
          child: Text(
            label,
            style: _labelStyle.copyWith(fontWeight: FontWeight.w600),
          ),
        ),
      ),
    );
  }
}

/// A segmented chip: filled when [selected], dimmed when not [enabled].
/// A [toggles] chip can be tapped while selected (to turn it off).
class ProductChip extends StatelessWidget {
  const ProductChip({
    super.key,
    required this.label,
    required this.selected,
    required this.enabled,
    required this.tooltip,
    required this.onTap,
    this.toggles = false,
  });

  final String label;
  final bool selected;
  final bool enabled;
  final String tooltip;
  final VoidCallback onTap;
  final bool toggles;

  @override
  Widget build(BuildContext context) {
    return Tooltip(
      message: tooltip,
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 3, vertical: 8),
        child: InkWell(
          onTap: enabled && (toggles || !selected) ? onTap : null,
          borderRadius: BorderRadius.circular(14),
          child: DecoratedBox(
            decoration: BoxDecoration(
              color: selected ? _accent : null,
              border: Border.all(
                color: selected
                    ? _accent
                    : (enabled ? _dimColor : kLoopBarDivider),
              ),
              borderRadius: BorderRadius.circular(14),
            ),
            child: Padding(
              padding: const EdgeInsets.symmetric(horizontal: 12),
              child: Center(
                widthFactor: 1,
                child: Text(
                  label,
                  style: _labelStyle.copyWith(
                    color: enabled ? _textColor : _dimColor,
                    fontWeight: selected ? FontWeight.w600 : FontWeight.w400,
                  ),
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }
}

/// The tooltip of HD where the product has it.
const hdTooltip = 'Super-resolution: ¼ km detail, about 6× the data (H)';

/// The HD switch: selected when on, disabled (saying why) where the
/// product has no HD.
class HdChip extends StatelessWidget {
  const HdChip({super.key, required this.controller});

  final RadarSourceController controller;

  @override
  Widget build(BuildContext context) {
    final reason = controller.hdUnavailableReason;
    return ProductChip(
      key: const Key('hdChip'),
      label: 'HD',
      selected: controller.hd && reason == null,
      enabled: reason == null,
      tooltip: reason ?? hdTooltip,
      toggles: true,
      onTap: controller.toggleHd,
    );
  }
}

/// The tooltip of Smooth where the product can be smoothed.
const smoothTooltip = 'Smooth: blend between bins for curved edges (M)';

/// The Smooth switch: selected when on, disabled (saying why) for HCA.
class SmoothChip extends StatelessWidget {
  const SmoothChip({super.key, required this.controller});

  final RadarSourceController controller;

  @override
  Widget build(BuildContext context) {
    final reason = controller.smoothUnavailableReason;
    return ProductChip(
      key: const Key('smoothChip'),
      label: 'Smooth',
      selected: controller.smooth && reason == null,
      enabled: reason == null,
      tooltip: reason ?? smoothTooltip,
      toggles: true,
      onTap: controller.toggleSmooth,
    );
  }
}

/// `More ▾`: the dual-pol products, spectrum width and the whole-volume
/// grids, grouped, each with a one-line description.
class MoreProductsMenu extends StatelessWidget {
  const MoreProductsMenu({super.key, required this.controller});

  final RadarSourceController controller;

  @override
  Widget build(BuildContext context) {
    final selected = controller.selectedProduct?.family;
    return PopupMenuButton<Family>(
      key: const Key('moreProducts'),
      tooltip: 'More products (4–8)',
      onSelected: (family) => controller.selectProduct(family),
      itemBuilder: (context) => [
        for (final (i, (group, families)) in moreProductGroups.indexed) ...[
          if (i > 0) const PopupMenuDivider(),
          PopupMenuItem<Family>(
            enabled: false,
            height: 28,
            child: Text(
              group,
              style: const TextStyle(fontSize: 11, fontWeight: FontWeight.w700),
            ),
          ),
          for (final family in families)
            CheckedPopupMenuItem<Family>(
              value: family,
              checked: family == selected,
              enabled: controller.offers(family),
              child: ListTile(
                dense: true,
                contentPadding: EdgeInsets.zero,
                title: Text(controller.familyName(family)),
                subtitle: Text(
                  controller.offers(family)
                      ? productDescriptions[family] ?? ''
                      : 'Not available from ${_networkName(controller)} sites',
                ),
              ),
            ),
        ],
      ],
      child: const Padding(
        padding: EdgeInsets.symmetric(horizontal: 10, vertical: 12),
        child: Text('More ▾', style: _labelStyle),
      ),
    );
  }
}

/// `Tilt 0.5° ▾`: the current family's tilts, lowest first, labelled by
/// their real angle once seen (`~` before), the lowest marked as such, and
/// stale ones marked. A tilt below 0.5° reads `Below 0.5° (x)` until a
/// frame shows its angle, then `Lowest (−0.2°)`. A grid's variants are named
/// by their label (`124 nmi ▾`, `Mid 24–33 kft ▾`), and ET and VIL, which
/// have one product each, show no menu.
class TiltMenu extends StatelessWidget {
  const TiltMenu({super.key, required this.controller});

  final RadarSourceController controller;

  @override
  Widget build(BuildContext context) {
    final selected = controller.selectedProduct;
    if (selected == null) return const SizedBox.shrink();
    final tilts = controller.tiltsOf(selected.family);
    if (tilts.length == 1 && tilts.single.id == 'v')
      return const SizedBox.shrink();
    final current = tilts.where((t) => t.id == selected.tiltId).firstOrNull;
    final grid = current != null && isWholeVolume(current);
    final label = current == null
        ? selected.tiltId
        : controller.labelOfTilt(selected.family, current);
    String entry(int i, TiltInfo t) {
      final stale = controller.isStale(selected.family, t.id);
      if (isSubHalfDegree(t)) {
        final real = controller.realAngle(selected.family, t.id);
        final angle = real == null ? null : angleLabel(real);
        final parts = [
          if (real == null)
            'Below 0.5° (${t.id})'
          else if (i == 0)
            'Lowest ($angle)'
          else
            angle!,
          if (stale) 'no recent scans',
        ];
        return parts.first +
            (parts.length > 1 ? ' (${parts.skip(1).join(', ')})' : '');
      }
      final lowest = i == 0 && !isLongRange(t) && !isWholeVolume(t);
      final parts = [
        controller.labelOfTilt(selected.family, t),
        if (lowest) 'lowest',
        if (isLongRange(t)) ?t.label,
        if (stale) 'no recent scans',
      ];
      return parts.first +
          (parts.length > 1 ? ' (${parts.skip(1).join(', ')})' : '');
    }

    return PopupMenuButton<String>(
      key: const Key('tiltMenu'),
      tooltip: selected.family == Family.precipitation
          ? 'Period (PageUp / PageDown)'
          : grid
          ? 'Range or layer (PageUp / PageDown)'
          : 'Tilt (PageUp / PageDown)',
      enabled: tilts.length > 1,
      initialValue: selected.tiltId,
      onSelected: controller.selectTilt,
      itemBuilder: (context) => [
        for (final (i, t) in tilts.indexed)
          PopupMenuItem(
            value: t.id,
            child: Text(
              entry(i, t),
              style: controller.isStale(selected.family, t.id)
                  ? const TextStyle(color: _dimColor)
                  : null,
            ),
          ),
      ],
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 12),
        child: Text(
          '${grid ? label : 'Tilt $label'}${tilts.length > 1 ? ' ▾' : ''}',
          key: const Key('tiltLabel'),
          style: _labelStyle,
        ),
      ),
    );
  }
}

/// The HD and Smooth items of the compact [ProductMenu].
const _hdMenuItem = 'hd';
const _smoothMenuItem = 'smooth';

/// The compact layout's product dropdown: every family, quick products
/// first, the unavailable ones disabled, then with [hdControl] an HD switch
/// and the Smooth switch.
class ProductMenu extends StatelessWidget {
  const ProductMenu({
    super.key,
    required this.controller,
    this.hdControl = false,
  });

  final RadarSourceController controller;
  final bool hdControl;

  @override
  Widget build(BuildContext context) {
    final selected = controller.selectedProduct?.family;
    final order = [
      ...quickFamilies,
      for (final (_, families) in moreProductGroups) ...families,
    ];
    final hdReason = controller.hdUnavailableReason;
    final smoothReason = controller.smoothUnavailableReason;
    return PopupMenuButton<Object>(
      key: const Key('productMenu'),
      tooltip: 'Product (1–8)',
      onSelected: (item) => switch (item) {
        Family family => controller.selectProduct(family),
        _hdMenuItem => controller.toggleHd(),
        _smoothMenuItem => controller.toggleSmooth(),
        _ => null,
      },
      itemBuilder: (context) => [
        for (final family in order)
          CheckedPopupMenuItem<Object>(
            value: family,
            checked: family == selected,
            enabled: controller.offers(family),
            child: Text(controller.familyName(family)),
          ),
        if (hdControl) ...[
          const PopupMenuDivider(),
          CheckedPopupMenuItem<Object>(
            key: const Key('hdMenuItem'),
            value: _hdMenuItem,
            checked: controller.hd && hdReason == null,
            enabled: hdReason == null,
            child: ListTile(
              dense: true,
              contentPadding: EdgeInsets.zero,
              title: const Text('HD'),
              subtitle: Text(
                hdReason ?? 'Super-resolution: ¼ km detail, about 6× the data',
              ),
            ),
          ),
        ],
        const PopupMenuDivider(),
        CheckedPopupMenuItem<Object>(
          key: const Key('smoothMenuItem'),
          value: _smoothMenuItem,
          checked: controller.smooth && smoothReason == null,
          enabled: smoothReason == null,
          child: ListTile(
            dense: true,
            contentPadding: EdgeInsets.zero,
            title: const Text('Smooth'),
            subtitle: Text(
              smoothReason ?? 'Blend between bins for curved edges',
            ),
          ),
        ),
      ],
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 12),
        child: Text(
          '${selected == null ? '' : controller.familyName(selected)} ▾',
          style: _labelStyle,
          maxLines: 1,
          softWrap: false,
          overflow: TextOverflow.ellipsis,
        ),
      ),
    );
  }
}

/// Product keys for everything below it (events bubble up from the focused
/// widget): `1`–`8` the families in [Family] order (Reflectivity, Velocity,
/// Storm-relative, Spectrum width, ZDR, CC, KDP, HCA), PageUp / PageDown the
/// next tilt up / down, `` ` `` the previous product, `M` the Smooth switch
/// (`S` is sites), and with [hdControl] `H` the HD switch.
class ProductShortcuts extends StatelessWidget {
  const ProductShortcuts({
    super.key,
    required this.controller,
    required this.child,
    this.hdControl = false,
  });

  final RadarSourceController controller;
  final Widget child;
  final bool hdControl;

  static const _digits = [
    LogicalKeyboardKey.digit1,
    LogicalKeyboardKey.digit2,
    LogicalKeyboardKey.digit3,
    LogicalKeyboardKey.digit4,
    LogicalKeyboardKey.digit5,
    LogicalKeyboardKey.digit6,
    LogicalKeyboardKey.digit7,
    LogicalKeyboardKey.digit8,
  ];

  @override
  Widget build(BuildContext context) {
    return Focus(
      canRequestFocus: false,
      skipTraversal: true,
      onKeyEvent: (node, event) {
        if (event is! KeyDownEvent || isChordPressed)
          return KeyEventResult.ignored;
        final key = event.logicalKey;
        final digit = _digits.indexOf(key);
        if (digit >= 0) {
          controller.selectProduct(Family.values[digit]);
        } else if (key == LogicalKeyboardKey.pageUp) {
          controller.stepTilt(1);
        } else if (key == LogicalKeyboardKey.pageDown) {
          controller.stepTilt(-1);
        } else if (key == LogicalKeyboardKey.backquote) {
          controller.previousProduct();
        } else if (hdControl && key == LogicalKeyboardKey.keyH) {
          if (controller.hdUnavailableReason == null) controller.toggleHd();
        } else if (key == LogicalKeyboardKey.keyM) {
          if (controller.smoothUnavailableReason == null) {
            controller.toggleSmooth();
          }
        } else {
          return KeyEventResult.ignored;
        }
        return KeyEventResult.handled;
      },
      child: child,
    );
  }
}
