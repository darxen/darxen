import 'package:darxen/main.dart';
import 'package:darxen/widgets/live_radar.dart';
import 'package:darxen/widgets/loop_control_bar.dart';
import 'package:darxen/widgets/product_toolbar.dart';
import 'package:darxen/widgets/radar_info_overlay.dart';
import 'package:darxen/widgets/radar_loop.dart';
import 'package:darxen/widgets/radar_source_controller.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'fake_catalog.dart';
import 'live_radar_controller_test.dart' show testAnnotationConfig;
import 'product_switch_test.dart' show uriForSite;
import 'site_switch_test.dart' show FakeSources;

/// A landscape phone: the status bar, 3-button navigation at the bottom and
/// a cutout on the left.
const bars = EdgeInsets.only(top: 24, bottom: 48, left: 32);
const window = Size(800, 600);

Widget inWindow(Widget child) => MaterialApp(
  home: MediaQuery(
    data: const MediaQueryData(size: window, padding: bars, viewPadding: bars),
    child: child,
  ),
);

void main() {
  testWidgets('the frame draws edge to edge, with light icons', (tester) async {
    await tester.pumpWidget(
      inWindow(AppFrame(child: Container(key: const Key('content')))),
    );
    expect(
      tester.getRect(find.byKey(const Key('content'))),
      Offset.zero & window,
      reason: 'under the system bars',
    );
    final style = tester.widget<AnnotatedRegion<SystemUiOverlayStyle>>(
      find.byType(AnnotatedRegion<SystemUiOverlayStyle>).first,
    );
    expect(style.value.statusBarColor, const Color(0x00000000));
    expect(style.value.systemNavigationBarColor, const Color(0x00000000));
    expect(style.value.statusBarIconBrightness, Brightness.light);
    expect(style.value.systemNavigationBarIconBrightness, Brightness.light);
  });

  testWidgets(
    'the bars paint under the system bars and keep their controls clear; '
    'the map fills the width',
    (tester) async {
      final fakes = FakeSources();
      final sources = RadarSourceController(
        'live://KTBW/N0Q',
        open: fakes.open,
        uriForSite: uriForSite,
        catalog: FakeCatalog(),
      );
      addTearDown(sources.dispose);
      await tester.pumpWidget(
        inWindow(
          AppFrame(
            child: ToolbarLayout(
              toolbar: ProductToolbar(
                controller: sources,
                onChooseRadar: () {},
              ),
              body: LiveRadarViewport(
                controller: sources.active!,
                config: ValueNotifier(testAnnotationConfig),
                sourceController: sources,
              ),
            ),
          ),
        ),
      );
      await tester.pump();

      Rect inside(Type bar) => tester.getRect(
        find
            .descendant(of: find.byType(bar), matching: find.byType(Material))
            .first,
      );
      Rect backdrop(Type bar) => tester.getRect(
        find.descendant(
          of: find.byType(bar),
          matching: find.byType(SystemBarBackdrop),
        ),
      );

      // The toolbar's colour runs to the top and left edges; its chips
      // start below the status bar and right of the cutout.
      expect(backdrop(ProductToolbar).topLeft, Offset.zero);
      expect(inside(ProductToolbar).top, 24);
      expect(inside(ProductToolbar).left, 32);

      // The loop bar's runs to the bottom; its controls sit above the
      // navigation bar.
      expect(backdrop(LoopControlBar).bottom, 600);
      expect(backdrop(LoopControlBar).left, 0);
      expect(inside(LoopControlBar).bottom, 600 - 48);
      expect(inside(LoopControlBar).left, 32);

      // The map spans the window's width, between the bars.
      final map = tester.getRect(find.byType(RadarLoopView));
      expect((map.left, map.right), (0, 800));
      final above = tester.getRect(
        find
            .descendant(
              of: find.byType(RadarLoopView),
              matching: find.byType(Expanded),
            )
            .first,
      );
      expect(above.top, inside(ProductToolbar).bottom);
      expect(above.bottom, backdrop(LoopControlBar).top);
    },
  );

  testWidgets('the overlay corners keep clear of what is left of the bars', (
    tester,
  ) async {
    late EdgeInsets free;
    late EdgeInsets car;
    await tester.pumpWidget(
      inWindow(
        Column(
          children: [
            Builder(
              builder: (context) {
                free = InfoInsets.of(context);
                return const SizedBox(height: 10);
              },
            ),
            InfoInsets(
              insets: const EdgeInsets.only(left: 300, bottom: 10),
              child: Builder(
                builder: (context) {
                  car = InfoInsets.of(context);
                  return const SizedBox(height: 10);
                },
              ),
            ),
          ],
        ),
      ),
    );
    expect(free, bars);
    // Given insets (the car's visible area) count where they're larger.
    expect(car, const EdgeInsets.only(top: 24, bottom: 48, left: 300));
  });

  group('back', () {
    testWidgets('closes an open sheet; with none, it leaves the app', (
      tester,
    ) async {
      await tester.pumpWidget(
        MaterialApp(
          theme: darxenTheme,
          home: Builder(
            builder: (context) => TextButton(
              onPressed: () => showModalBottomSheet<void>(
                context: context,
                builder: (_) => const SizedBox(key: Key('sheet'), height: 200),
              ),
              child: const Text('open'),
            ),
          ),
        ),
      );
      // Nothing open: not handled, so Android finishes the activity.
      expect(await tester.binding.handlePopRoute(), isFalse);

      await tester.tap(find.text('open'));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('sheet')), findsOneWidget);
      expect(await tester.binding.handlePopRoute(), isTrue);
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('sheet')), findsNothing);
    });

    test('pages follow the predictive back gesture on Android', () {
      expect(
        darxenTheme.pageTransitionsTheme.builders[TargetPlatform.android],
        isA<PredictiveBackPageTransitionsBuilder>(),
      );
    });
  });
}
