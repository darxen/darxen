import 'package:darxen/src/rust/api/products.dart';
import 'package:darxen/widgets/about_page.dart';
import 'package:darxen/widgets/product_toolbar.dart';
import 'package:darxen/widgets/radar_source_controller.dart';
import 'package:darxen/widgets/storm_layers_menu.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'fake_catalog.dart';
import 'product_switch_test.dart' show frameInfo, uriForSite;
import 'radar_loop_player_test.dart' show window;
import 'site_switch_test.dart' show FakeSources;

void main() {
  late FakeSources fakes;
  late RadarSourceController sources;

  /// The toolbar over a focused box, [width] wide, showing [uri].
  Future<void> pumpBar(
    WidgetTester tester, {
    String uri = 'live://KTBW/N0Q',
    double width = 900,
    VoidCallback? onChooseRadar,
    double textScale = 1,
  }) async {
    fakes = FakeSources();
    sources = RadarSourceController(
      uri,
      open: fakes.open,
      uriForSite: uriForSite,
      catalog: FakeCatalog(),
    );
    addTearDown(sources.dispose);
    await tester.pumpWidget(
      MaterialApp(
        builder: (context, child) => MediaQuery(
          data: MediaQuery.of(context)
              .copyWith(textScaler: TextScaler.linear(textScale)),
          child: child!,
        ),
        home: Align(
          alignment: Alignment.topLeft,
          child: SizedBox(
            width: width,
            height: 400,
            child: ProductShortcuts(
              controller: sources,
              child: Column(
                children: [
                  ProductToolbar(
                    controller: sources,
                    onChooseRadar: onChooseRadar,
                  ),
                  const Expanded(
                    child: Focus(autofocus: true, child: SizedBox.expand()),
                  ),
                ],
              ),
            ),
          ),
        ),
      ),
    );
    // Not a live site (`mock://`): nothing to send.
    if (uri.startsWith('live://')) await fakes.send(tester, uri, window(0, 3));
    await tester.pump();
  }

  Finder chip(Family f) => find.byKey(ValueKey('chip-${f.name}'));
  String tiltText(WidgetTester tester) =>
      tester.widget<Text>(find.byKey(const Key('tiltLabel'))).data!;
  ProductChip chipWidget(WidgetTester tester, Family f) =>
      tester.widget<ProductChip>(chip(f));

  testWidgets('the quick chips select, the selected one filled', (
    tester,
  ) async {
    await pumpBar(tester);
    expect(find.text('Reflectivity'), findsOneWidget);
    expect(find.text('Velocity'), findsOneWidget);
    expect(find.text('Storm-relative'), findsOneWidget);
    expect(chipWidget(tester, Family.reflectivity).selected, isTrue);

    await tester.tap(chip(Family.velocity));
    await tester.pump();
    expect(fakes.opened.last.$1, 'live://KTBW/N0U');
    expect(
      chipWidget(tester, Family.velocity).selected,
      isTrue,
      reason: 'marked while it loads',
    );
    expect(chipWidget(tester, Family.reflectivity).selected, isFalse);
  });

  testWidgets(
    'More lists grouped products with descriptions; the choice becomes a fourth chip',
    (tester) async {
      await pumpBar(tester);
      expect(chip(Family.correlationCoefficient), findsNothing);
      await tester.tap(find.byKey(const Key('moreProducts')));
      await tester.pumpAndSettle();
      expect(find.text('Dual-pol'), findsOneWidget);
      expect(find.text('Doppler'), findsOneWidget);
      expect(
        find.text(productDescriptions[Family.correlationCoefficient]!),
        findsOneWidget,
      );
      expect(find.text('Hydrometeor classification'), findsOneWidget);

      await tester.tap(find.text('Correlation coefficient'));
      await tester.pumpAndSettle();
      expect(fakes.opened.last.$1, 'live://KTBW/N0C');
      await fakes.send(tester, 'live://KTBW/N0C', window(0, 3));
      expect(chip(Family.correlationCoefficient), findsOneWidget);
      expect(
        chipWidget(tester, Family.correlationCoefficient).selected,
        isTrue,
      );

      // Back to a quick product: the fourth chip goes.
      await tester.tap(chip(Family.reflectivity));
      await tester.pump();
      expect(chip(Family.correlationCoefficient), findsNothing);
    },
  );

  testWidgets('tilts show the real angle once known, ~ before', (tester) async {
    await pumpBar(tester);
    expect(tiltText(tester), 'Tilt ~0.5° ▾');
    sources.noteFrame(frameInfo(elevation: 0.48));
    await tester.pump();
    expect(tiltText(tester), 'Tilt 0.5° ▾');

    await tester.tap(find.byKey(const Key('tiltMenu')));
    await tester.pumpAndSettle();
    expect(find.text('0.5° (lowest)'), findsOneWidget);
    expect(find.text('~0.9°'), findsOneWidget);
    await tester.tap(find.text('~1.3°'));
    await tester.pumpAndSettle();
    expect(fakes.opened.last.$1, 'live://KTBW/N1Q');
  });

  testWidgets(
    'at KMAX the tilt below 0.5° comes first, is the default, and empty ones hide',
    (tester) async {
      expect(
        uriForSite('KMAX', ''),
        'live://KMAX/NXQ',
        reason: 'the default at the four sites',
      );
      await pumpBar(tester, uri: 'live://KMAX/NXQ');
      expect(tiltText(tester), 'Tilt below 0.5° ▾');
      List<String> entries() => tester
          .widgetList<PopupMenuItem<String>>(find.byType(PopupMenuItem<String>))
          .map((i) => ((i.child! as Text).data!))
          .toList();
      String? initial() => tester
          .widget<PopupMenuButton<String>>(find.byKey(const Key('tiltMenu')))
          .initialValue;

      await tester.tap(find.byKey(const Key('tiltMenu')));
      await tester.pumpAndSettle();
      expect(entries().take(4), [
        'Below 0.5° (x)',
        'Below 0.5° (y)',
        'Below 0.5° (z)',
        '~0.5°',
      ]);
      expect(initial(), 'x', reason: 'selected');
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await tester.pumpAndSettle();

      // A frame shows the real angle.
      sources.noteFrame(frameInfo(elevation: -0.2));
      await tester.pump();
      expect(tiltText(tester), 'Tilt −0.2° ▾');
      await tester.tap(find.byKey(const Key('tiltMenu')));
      await tester.pumpAndSettle();
      expect(entries().first, 'Lowest (−0.2°)');

      // `y`'s directory is empty: it leaves the menu; `x` never does.
      await tester.tap(find.text('Below 0.5° (y)'));
      await tester.pumpAndSettle();
      expect(fakes.opened.last.$1, 'live://KMAX/NYQ');
      await fakes.send(tester, 'live://KMAX/NYQ', const [], noFrames: true);
      await tester.tap(find.byKey(const Key('tiltMenu')));
      await tester.pumpAndSettle();
      expect(entries().take(3), ['Lowest (−0.2°)', 'Below 0.5° (z)', '~0.5°']);
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await tester.pumpAndSettle();

      // From x, a family without tilts below 0.5° goes to 0.5°.
      sources.selectTilt('x');
      sources.selectProduct(Family.stormRelativeVelocity);
      expect(fakes.opened.last.$1, 'live://KMAX/N0S');
    },
  );

  testWidgets(
    'the whole-volume grids: a More group, labelled variants, no menu for ET and VIL',
    (tester) async {
      await pumpBar(tester, uri: 'live://KTBW/N1Q');
      await tester.tap(find.byKey(const Key('moreProducts')));
      await tester.pumpAndSettle();
      expect(find.text('Whole volume'), findsOneWidget);
      expect(find.text(productDescriptions[Family.echoTops]!), findsOneWidget);
      await tester.ensureVisible(find.text('Composite reflectivity'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Composite reflectivity'));
      await tester.pumpAndSettle();
      expect(
        fakes.opened.last.$1,
        'live://KTBW/NCR',
        reason: 'a grid starts at its first variant',
      );
      await fakes.send(tester, 'live://KTBW/NCR', window(0, 3));
      expect(tiltText(tester), '124 nmi ▾');

      await tester.tap(find.byKey(const Key('tiltMenu')));
      await tester.pumpAndSettle();
      expect(find.text('248 nmi'), findsOneWidget);
      await tester.tap(find.text('248 nmi'));
      await tester.pumpAndSettle();
      expect(fakes.opened.last.$1, 'live://KTBW/NCZ');
      await fakes.send(tester, 'live://KTBW/NCZ', window(0, 3));

      sources.selectProduct(Family.layerReflectivity);
      await fakes.send(tester, 'live://KTBW/NLA', window(0, 3));
      expect(tiltText(tester), 'Low 0–24 kft ▾');
      await tester.tap(find.byKey(const Key('tiltMenu')));
      await tester.pumpAndSettle();
      final entries = tester
          .widgetList<PopupMenuItem<String>>(find.byType(PopupMenuItem<String>))
          .map((i) => (i.child! as Text).data!)
          .toList();
      expect(entries, [
        'Low 0–24 kft',
        'Mid 24–33 kft',
        'High 33–60 kft',
      ], reason: 'no "lowest" for layers');
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await tester.pumpAndSettle();

      sources.selectProduct(Family.echoTops);
      await fakes.send(tester, 'live://KTBW/EET', window(0, 3));
      expect(
        find.byKey(const Key('tiltMenu')),
        findsNothing,
        reason: 'ET has one product',
      );
      expect(sources.productLabel(sources.selectedProduct!), 'Echo tops');

      // Back to reflectivity: the 1.3° tilt shown before the grids.
      await tester.tap(chip(Family.reflectivity));
      await tester.pump();
      expect(
        (sources.selectedProduct!.family, sources.selectedProduct!.tiltId),
        (Family.reflectivity, '1'),
      );
    },
  );

  testWidgets(
    'precipitation: a More group, periods in the tilt menu, none for the rate',
    (tester) async {
      await pumpBar(tester, uri: 'live://KTBW/N1Q');
      await tester.tap(find.byKey(const Key('moreProducts')));
      await tester.pumpAndSettle();
      await tester.ensureVisible(find.text('Precipitation rate'));
      await tester.pumpAndSettle();
      expect(
        find.text('Precipitation'),
        findsNWidgets(2),
        reason: 'group and family',
      );
      expect(
        find.text(productDescriptions[Family.precipitationRate]!),
        findsOneWidget,
      );
      await tester.ensureVisible(find.text('Precipitation').last);
      await tester.pumpAndSettle();
      await tester.tap(find.text('Precipitation').last);
      await tester.pumpAndSettle();
      expect(fakes.opened.last.$1, 'live://KTBW/DAA');
      await fakes.send(tester, 'live://KTBW/DAA', window(0, 3));
      expect(tiltText(tester), '1 hour ▾');

      await tester.tap(find.byKey(const Key('tiltMenu')));
      await tester.pumpAndSettle();
      final entries = tester
          .widgetList<PopupMenuItem<String>>(find.byType(PopupMenuItem<String>))
          .map((i) => (i.child! as Text).data!)
          .toList();
      expect(entries, ['1 hour', '3 hours', '24 hours', 'Storm total']);
      await tester.tap(find.text('24 hours'));
      await tester.pumpAndSettle();
      expect(fakes.opened.last.$1, 'live://KTBW/DU6');

      sources.selectProduct(Family.precipitationRate);
      await fakes.send(tester, 'live://KTBW/DPR', window(0, 3));
      expect(find.byKey(const Key('tiltMenu')), findsNothing);

      // Back to reflectivity: the 1.3° tilt shown before.
      await tester.tap(chip(Family.reflectivity));
      await tester.pump();
      expect(sources.selectedProduct!.tiltId, '1');
    },
  );

  testWidgets('a TDWR has no precipitation', (tester) async {
    await pumpBar(tester, uri: 'live://TTPA/TZL');
    expect(sources.offers(Family.precipitation), isFalse);
    expect(sources.offers(Family.precipitationRate), isFalse);
  });

  testWidgets('a TDWR offers CR 124, ET and VIL', (tester) async {
    await pumpBar(tester, uri: 'live://TTPA/TZL');
    expect(sources.offers(Family.compositeReflectivity), isTrue);
    expect(sources.offers(Family.layerReflectivity), isFalse);
    sources.selectProduct(Family.vil);
    expect(fakes.opened.last.$1, 'live://TTPA/NVL');
    await fakes.send(tester, 'live://TTPA/NVL', window(0, 3));
    expect(sources.selectedIsTdwr, isTrue);
    sources.selectProduct(Family.reflectivity);
    expect(
      sources.selectedProduct!.tiltId,
      'lr',
      reason: 'long range, as before the grid',
    );
  });

  testWidgets('a TDWR disables the families it lacks', (tester) async {
    await pumpBar(tester, uri: 'live://TTPA/TZL');
    expect(chipWidget(tester, Family.reflectivity).enabled, isTrue);
    expect(chipWidget(tester, Family.velocity).enabled, isTrue);
    final srv = chipWidget(tester, Family.stormRelativeVelocity);
    expect(
      (srv.enabled, srv.tooltip),
      (false, 'Not available from TDWR sites'),
    );
    expect(tiltText(tester), 'Tilt long range ▾');
    await tester.tap(find.byKey(const Key('moreProducts')));
    await tester.pumpAndSettle();
    final cc = tester.widget<CheckedPopupMenuItem<Object>>(
      find.ancestor(
        of: find.text('Correlation coefficient'),
        matching: find.byWidgetPredicate(
          (w) => w is CheckedPopupMenuItem<Object>,
        ),
      ),
    );
    expect(cc.enabled, isFalse);
    await tester.sendKeyEvent(LogicalKeyboardKey.escape); // closes the menu
    await tester.pumpAndSettle();
    expect(find.text('Dual-pol'), findsNothing);

    await tester.ensureVisible(chip(Family.stormRelativeVelocity));
    await tester.pumpAndSettle();
    await tester.tap(chip(Family.stormRelativeVelocity));
    await tester.pump();
    expect(fakes.opened.length, 1, reason: 'disabled');
  });

  testWidgets('large text: the bar grows so its labels are not clipped', (
    tester,
  ) async {
    expect(productBarHeight(TextScaler.noScaling), kProductBarHeight);
    await tester.binding.setSurfaceSize(const Size(1400, 800));
    addTearDown(() => tester.binding.setSurfaceSize(null));
    // The narrow and wide layouts (the test font is wider than Roboto).
    for (final width in [1200.0, 600.0]) {
      await pumpBar(tester, width: width, textScale: 2, onChooseRadar: () {});
      final bar = tester.getRect(find.byType(ProductToolbar));
      expect(bar.height, productBarHeight(const TextScaler.linear(2)));
      expect(bar.height, greaterThan(kProductBarHeight));
      for (final label in [
        find.text('KTBW ▾'),
        find.byKey(const Key('tiltLabel')),
      ]) {
        final r = tester.getRect(label);
        expect(r.top, greaterThanOrEqualTo(bar.top), reason: '$width');
        expect(r.bottom, lessThanOrEqualTo(bar.bottom), reason: '$width');
      }
    }
    // Narrow: the spare width is all the product dropdown's, so it shows.
    final tilt = tester.getRect(find.byKey(const Key('tiltMenu')));
    final storms = tester.getRect(find.byType(StormLayersMenu));
    expect(tilt.right, closeTo(storms.left, 0.5), reason: 'no gap left');
  });

  testWidgets('narrow: two dropdowns, product and tilt', (tester) async {
    await pumpBar(tester, width: 400);
    expect(chip(Family.reflectivity), findsNothing);
    expect(find.byKey(const Key('productMenu')), findsOneWidget);
    expect(find.byKey(const Key('tiltMenu')), findsOneWidget);
    await tester.tap(find.byKey(const Key('productMenu')));
    await tester.pumpAndSettle();
    final labels = tester
        .widgetList<CheckedPopupMenuItem<Object>>(
          find.byType(CheckedPopupMenuItem<Object>),
        )
        .map((i) => i.value)
        .toList();
    expect(labels.take(3), quickFamilies, reason: 'quick products first');
    await tester.tap(find.text('Spectrum width'));
    await tester.pumpAndSettle();
    expect(fakes.opened.last.$1, 'live://KTBW/NSW');
  });

  testWidgets(
    'keys: 1–8 products, PageUp / PageDown tilts, ` the previous product',
    (tester) async {
      await pumpBar(tester);
      await tester.sendKeyEvent(LogicalKeyboardKey.digit2);
      expect(fakes.opened.last.$1, 'live://KTBW/N0U');
      await fakes.send(tester, 'live://KTBW/N0U', window(0, 3));

      await tester.sendKeyEvent(LogicalKeyboardKey.pageUp);
      expect(fakes.opened.last.$1, 'live://KTBW/NAU');
      await fakes.send(tester, 'live://KTBW/NAU', window(0, 3));
      await tester.sendKeyEvent(LogicalKeyboardKey.pageDown);
      expect(
        sources.activeUri,
        'live://KTBW/N0U',
        reason: 'the warm product, at once',
      );

      await tester.sendKeyEvent(LogicalKeyboardKey.backquote);
      expect(sources.activeUri, 'live://KTBW/NAU');

      for (final (key, uri) in [
        (
          LogicalKeyboardKey.digit3,
          'N0S',
        ), // 0.9° is as near 0.5° as 1.3°: the lower wins
        (LogicalKeyboardKey.digit4, 'NSW'),
        // Spectrum width has tilt 0 only: the rest follow it there.
        (LogicalKeyboardKey.digit5, 'N0X'),
        (LogicalKeyboardKey.digit6, 'N0C'),
        (LogicalKeyboardKey.digit7, 'N0K'),
        (LogicalKeyboardKey.digit8, 'N0H'),
        (LogicalKeyboardKey.digit1, 'N0Q'),
      ]) {
        await tester.sendKeyEvent(key);
        expect(fakes.opened.last.$1, 'live://KTBW/$uri', reason: '$key');
      }
    },
  );

  for (final (name, uri, width) in [
    ('wide', 'live://KTBW/N0Q', 900.0),
    ('compact', 'live://KTBW/N0Q', 400.0),
    ('no radar yet', 'mock://', 900.0),
    ('no radar yet, narrow', 'mock://', 360.0),
  ]) {
    testWidgets('$name: the menu opens About Darxen', (tester) async {
      await pumpBar(tester, uri: uri, width: width, onChooseRadar: () {});
      if (uri == 'mock://') {
        expect(
          tester.widget<ProductChip>(chip(Family.reflectivity)).enabled,
          isFalse,
          reason: 'the bar before a radar is chosen',
        );
      }
      await tester.tap(find.byKey(const Key('appMenu')));
      await tester.pumpAndSettle();
      await tester.tap(find.text('About Darxen'));
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 500));
      expect(find.byType(AboutPage), findsOneWidget);
    });
  }
}
