import 'package:darxen/src/rust/api/sites.dart';
import 'package:darxen/widgets/location_layer.dart';
import 'package:darxen/widgets/radar_chooser.dart';
import 'package:darxen/widgets/radar_viewport.dart' show viewMatrix;
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'fake_startup.dart';

void main() {
  late List<String> picked;
  late int closed;

  Future<RadarChooserPanelState> pump(
    WidgetTester tester, {
    List<String> recent = const [],
    GeoPoint? near,
    bool dismissible = true,
  }) async {
    picked = [];
    closed = 0;
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: RadarChooserPanel(
            key: UniqueKey(),
            directory: FakeSiteDirectory(),
            recentSites: recent,
            near: near,
            dismissible: dismissible,
            onSelected: picked.add,
            onClose: () => closed++,
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();
    return tester.state<RadarChooserPanelState>(find.byType(RadarChooserPanel));
  }

  List<String> titles(RadarChooserPanelState s) => [
    for (final (t, _) in s.sections) t,
  ];
  List<String> labels(RadarChooserPanelState s, String section) => [
    for (final r in s.sections.firstWhere((x) => x.$1 == section).$2) r.label,
  ];

  Future<void> type(WidgetTester tester, String text) async {
    await tester.enterText(find.byKey(const Key('chooserSearch')), text);
    await tester.pump(const Duration(milliseconds: 100));
    await tester.pumpAndSettle();
  }

  testWidgets('empty: Recent, then Near you', (tester) async {
    final s = await pump(
      tester,
      recent: ['KJAX', 'KTLX'],
      near: const GeoPoint(latDeg: 28.05, lonDeg: -82.45),
    );
    expect(titles(s), ['Recent', 'Near you']);
    expect(labels(s, 'Recent').first, startsWith('KJAX · Jacksonville, FL · '));
    expect(
      labels(s, 'Near you').first,
      matches(RegExp(r'^(KTBW|TTPA) · Tampa, FL · \d+ km$')),
    );
    expect(find.text('WSR-88D'), findsWidgets);
    expect(find.text('TDWR'), findsWidgets, reason: 'network badges');

    final none = await pump(tester);
    expect(titles(none), isEmpty, reason: 'nothing recent, no fix');
  });

  testWidgets('a ZIP code lists radars by distance from it', (tester) async {
    final s = await pump(tester);
    await type(tester, '33612');
    expect(titles(s), ['Matches']);
    expect(
      labels(s, 'Matches').first,
      matches(RegExp(r'^(KTBW|TTPA) · Tampa, FL · \d+ km from 33612$')),
    );
  });

  testWidgets('cities map to their nearest radar', (tester) async {
    final s = await pump(tester);
    await type(tester, 'spring');
    expect(titles(s), ['Matches', 'Cities']);
    expect(labels(s, 'Matches'), [startsWith('KSGF · Springfield, MO')]);
    expect(
      labels(s, 'Cities').first,
      matches(RegExp(r'^Springfield \(pop\. 167k\) → KSGF · \d+ km$')),
    );
    expect(
      labels(s, 'Cities'),
      hasLength(2),
      reason: 'two Springfields, told apart by population and radar',
    );
  });

  testWidgets('arrow keys and Enter pick; a tap picks', (tester) async {
    final s = await pump(tester);
    await type(tester, 'FL');
    final rows = labels(s, 'Matches');
    expect(rows.length, greaterThan(2));
    await tester.sendKeyEvent(LogicalKeyboardKey.arrowDown);
    await tester.sendKeyEvent(LogicalKeyboardKey.arrowDown);
    await tester.sendKeyEvent(LogicalKeyboardKey.arrowUp);
    await tester.pump();
    expect(s.highlight, 1);
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    expect(picked, [rows[1].split(' ').first]);

    await tester.tap(find.byKey(const ValueKey('chooserRow-0')));
    expect(picked.last, rows[0].split(' ').first);
  });

  testWidgets('Esc closes, except on first launch', (tester) async {
    await pump(tester);
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    expect(closed, 1);
    await pump(tester, dismissible: false);
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    expect(closed, 0);
  });

  testWidgets('no match says what to try', (tester) async {
    await pump(tester);
    await type(tester, 'xyz');
    expect(
      find.text("No radar matches 'xyz'. Try a ZIP code or a state like FL"),
      findsOneWidget,
    );
  });

  testWidgets(
    'showRadarChooser completes with the pick, as a sheet when narrow',
    (tester) async {
      late BuildContext ctx;
      Future<String?> open(Size size) async {
        tester.view.physicalSize = size;
        tester.view.devicePixelRatio = 1;
        await tester.pumpWidget(
          MaterialApp(
            home: Builder(
              builder: (context) {
                ctx = context;
                return const SizedBox.expand();
              },
            ),
          ),
        );
        final result = showRadarChooser(ctx, directory: FakeSiteDirectory());
        await tester.pumpAndSettle();
        await type(tester, 'TLX');
        await tester.sendKeyEvent(LogicalKeyboardKey.enter);
        await tester.pumpAndSettle();
        return result;
      }

      addTearDown(tester.view.reset);
      expect(await open(const Size(1000, 800)), 'KTLX');
      expect(find.byType(Dialog), findsNothing);
      expect(
        await open(const Size(400, 800)),
        'KTLX',
        reason: 'the bottom sheet',
      );
    },
  );

  testWidgets(
    'on first launch, back closes the chooser, sheet or dialog, with no pick',
    (tester) async {
      late BuildContext ctx;
      addTearDown(tester.view.reset);
      for (final size in const [Size(400, 800), Size(1000, 800)]) {
        tester.view.physicalSize = size;
        tester.view.devicePixelRatio = 1;
        await tester.pumpWidget(
          MaterialApp(
            home: Builder(
              builder: (context) {
                ctx = context;
                return const SizedBox.expand();
              },
            ),
          ),
        );
        final result = showRadarChooser(
          ctx,
          directory: FakeSiteDirectory(),
          dismissible: false,
        );
        await tester.pumpAndSettle();
        expect(find.byType(RadarChooserPanel), findsOneWidget);
        expect(await tester.binding.handlePopRoute(), isTrue);
        await tester.pumpAndSettle();
        expect(find.byType(RadarChooserPanel), findsNothing, reason: '$size');
        expect(await result, isNull);
      }
    },
  );

  test(
    'the location dot sits at the projected fix and its ring scales with zoom',
    () {
      const marker = LocationMarker(xKm: 100, yKm: 50, accuracyKm: 5);
      const size = Size(800, 600);
      // Zoom 1: 300 px for 460 km.
      final at = LocationPainter.dotAt(marker, size, 460, Matrix4.identity());
      const pxPerKm = 300 / 460;
      expect(at.dx, closeTo(400 + 100 * pxPerKm, 1e-9));
      expect(at.dy, closeTo(300 - 50 * pxPerKm, 1e-9));
      final r1 = LocationPainter.accuracyRadius(
        marker,
        size,
        460,
        Matrix4.identity(),
      );
      final r2 = LocationPainter.accuracyRadius(
        marker,
        size,
        460,
        viewMatrix(2, Offset.zero),
      );
      expect(r1, closeTo(5 * pxPerKm, 1e-9));
      expect(r2, closeTo(2 * r1, 1e-9));
      expect(
        LocationPainter.accuracyRadius(
          const LocationMarker(xKm: 0, yKm: 0, accuracyKm: 0.5),
          size,
          460,
          Matrix4.identity(),
        ),
        0,
        reason: 'no ring under 1 km',
      );
    },
  );
}
