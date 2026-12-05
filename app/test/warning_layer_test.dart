import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:clock/clock.dart';
import 'package:darxen/src/warning_feed.dart';
import 'package:darxen/widgets/radar_geometry.dart';
import 'package:darxen/widgets/radar_info_overlay.dart';
import 'package:darxen/widgets/warning_painter.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:http/http.dart' as http;
import 'package:http/testing.dart';
import 'package:material_ui/material_ui.dart';

import 'live_radar_controller_test.dart' show testAnnotationConfig;
import 'warning_feed_test.dart' show FakeWarningStore;

/// Records path draws; every other canvas call is a no-op.
class RecordingCanvas implements Canvas {
  final paths = <(ui.Path, Paint)>[];

  @override
  void drawPath(ui.Path path, Paint paint) => paths.add((path, paint));

  @override
  dynamic noSuchMethod(Invocation invocation) => null;
}

WarningShape shape({
  String key = 'KTAE.TO.W.0056.2026',
  int color = 0xFFFF2020,
  double width = 2.5,
  double fill = 0,
  List<double> ring = const [10, 10, 50, 10, 50, 40, 10, 40, 10, 10],
  int expires = 0,
}) => WarningShape(
  key: key,
  phenomenon: 'TO',
  event: 'Tornado Warning',
  shortName: 'tornado',
  severity: 6,
  color: color,
  widthPx: width,
  fillAlpha: fill,
  ringKm: Float32List.fromList(ring),
  expiresEpoch: expires,
  source: 'NWS',
);

WarningDetail detail({
  String? motion = 'moving NE at 37 mph',
  int expires = 1796000000 + 23 * 60,
}) => WarningDetail(
  key: 'KTAE.TO.W.0056.2026',
  phenomenon: 'TO',
  event: 'Tornado Warning',
  office: 'KTAE',
  senderName: 'NWS Tallahassee FL',
  headline: 'Tornado Warning issued November 29 at 6:23PM CST',
  description:
      'At 623 PM CST, a severe thunderstorm capable of producing a tornado…',
  instruction: 'TAKE COVER NOW!',
  vtec: '/O.NEW.KTAE.TO.W.0056.261130T0023Z-261130T0100Z/',
  action: 'NEW',
  motion: motion,
  tags: const ['Tornado: radar indicated'],
  issuedEpoch: 1796000000,
  sentEpoch: 1796000000,
  expiresEpoch: expires,
  source: 'NWS',
);

WarningLayer layerWith(FakeWarningStore store) => WarningLayer(
  WarningFeed(
    store: store,
    client: MockClient((_) async => http.Response('{}', 200)),
  ),
);

void main() {
  group('WarningPainter', () {
    test('strokes each ring cased, the outline over it, fill underneath', () {
      final canvas = RecordingCanvas();
      // 400 × 400 over 200 km: 1 px/km, so widths are pixels.
      WarningPainter(
        shapes: [
          shape(key: 'severe', color: 0xFFFFD700),
          shape(width: 3.5, fill: 0.2),
        ],
        maxRangeKm: 200,
      ).paint(canvas, const Size(400, 400));
      final draws = [
        for (final (_, p) in canvas.paths)
          (p.color.toARGB32(), p.style, p.strokeWidth),
      ];
      expect(
        draws,
        [
          (0x99101418, PaintingStyle.stroke, closeToWidth(2.5 + 2)),
          (0xFFFFD700, PaintingStyle.stroke, closeToWidth(2.5)),
          // The emphasized tornado warning: a 20 % fill, then heavier lines.
          (0x33FF2020, PaintingStyle.fill, anything),
          (0x99101418, PaintingStyle.stroke, closeToWidth(3.5 + 2)),
          (0xFFFF2020, PaintingStyle.stroke, closeToWidth(3.5)),
        ].map((d) => _DrawMatcher(d.$1, d.$2, d.$3)).toList(),
      );
      final bounds = canvas.paths.first.$1.getBounds();
      expect(
        bounds,
        const Rect.fromLTRB(10, 10, 50, 40),
        reason: 'drawn in km',
      );
    });

    test('nothing to draw for no shapes or a degenerate ring', () {
      final canvas = RecordingCanvas();
      WarningPainter(
        shapes: const [],
        maxRangeKm: 200,
      ).paint(canvas, const Size(400, 400));
      WarningPainter(
        shapes: [
          shape(ring: const [0, 0, 1, 1]),
        ],
        maxRangeKm: 200,
      ).paint(canvas, const Size(400, 400));
      expect(canvas.paths, isEmpty);
    });
  });

  test('shapesInView keeps rings that reach the canvas', () {
    final geometry = RadarGeometry.fromView(
      const Size(400, 400),
      200,
      Matrix4.identity(),
    );
    final near = shape(key: 'near');
    final far = shape(key: 'far', ring: const [500, 500, 600, 500, 600, 600]);
    final edge = shape(key: 'edge', ring: const [190, 0, 400, 0, 400, 30]);
    expect(
      shapesInView(
        [near, far, edge],
        geometry,
        const Size(400, 400),
      ).map((s) => s.key),
      ['near', 'edge'],
    );
  });

  test('expiresIn', () {
    expect(expiresIn(1000 + 23 * 60, 1000), 'expires in 23 min');
    expect(expiresIn(1000 + 65 * 60, 1000), 'expires in 1 h 5 min');
    expect(expiresIn(1000 - 4 * 60, 1000), 'expired 4 min ago');
  });

  group('WarningLayer', () {
    test('caches the shapes per frame until the feed changes', () {
      final store = FakeWarningStore()..shapes = [shape()];
      final layer = layerWith(store);
      addTearDown(layer.dispose);
      expect(layer.shapesAt(100, 27.7, -82.4), hasLength(1));
      layer.shapesAt(100, 27.7, -82.4);
      expect(store.asked, [(100, 27.7, -82.4)], reason: 'cached');
      layer.shapesAt(400, 27.7, -82.4);
      expect(store.asked.last, (
        400,
        27.7,
        -82.4,
      ), reason: 'another frame time');
      var notified = 0;
      layer.addListener(() => notified++);
      (layer.feed.revision as ValueNotifier<int>).value++;
      expect(notified, 1);
      layer.shapesAt(400, 27.7, -82.4);
      expect(
        store.asked,
        hasLength(3),
        reason: 'asked again after new warnings',
      );
    });

    test('a hidden layer hits nothing', () {
      final store = FakeWarningStore()..detail = detail();
      final layer = layerWith(store);
      addTearDown(layer.dispose);
      expect(layer.hitTest(100, 0, 0, 1, 1)?.key, 'KTAE.TO.W.0056.2026');
      layer.toggle();
      expect(layer.visible, isFalse);
      expect(layer.hitTest(100, 0, 0, 1, 1), isNull);
    });
  });

  testWidgets('W hides and shows the warning layer', (tester) async {
    final layer = layerWith(FakeWarningStore());
    addTearDown(layer.dispose);
    await tester.pumpWidget(
      WarningScope(
        layer: layer,
        child: RadarInfoShortcuts(
          config: ValueNotifier(testAnnotationConfig),
          child: const SizedBox.expand(),
        ),
      ),
    );
    await tester.sendKeyEvent(LogicalKeyboardKey.keyW);
    expect(layer.visible, isFalse);
    await tester.sendKeyEvent(LogicalKeyboardKey.keyW);
    expect(layer.visible, isTrue);
  });

  testWidgets(
    'the details sheet shows the headline, facts and selectable text',
    (tester) async {
      await withClock(
        Clock.fixed(DateTime.fromMillisecondsSinceEpoch(1796000000 * 1000)),
        () async {
          await tester.pumpWidget(
            MaterialApp(
              home: Scaffold(body: WarningDetailsSheet(detail: detail())),
            ),
          );
        },
      );
      expect(
        find.text('Tornado Warning issued November 29 at 6:23PM CST'),
        findsOneWidget,
      );
      expect(find.text('Tornado Warning · NWS Tallahassee FL'), findsOneWidget);
      expect(find.text('expires in 23 min'), findsOneWidget);
      expect(find.text('moving NE at 37 mph'), findsOneWidget);
      expect(find.text('Tornado: radar indicated'), findsOneWidget);
      final text = tester
          .widget<SelectableText>(find.byType(SelectableText).first)
          .data!;
      expect(text, contains('capable of producing a tornado'));
      expect(text, endsWith('TAKE COVER NOW!'));
    },
  );
}

Matcher closeToWidth(double px) => closeTo(px, 1e-6);

/// Matches a `(argb, style, width)` draw.
class _DrawMatcher extends Matcher {
  _DrawMatcher(this.argb, this.style, this.width);

  final int argb;
  final PaintingStyle style;
  final Matcher width;

  @override
  bool matches(Object? item, Map<dynamic, dynamic> matchState) =>
      item is (int, PaintingStyle, double) &&
      item.$1 == argb &&
      item.$2 == style &&
      width.matches(item.$3, matchState);

  @override
  Description describe(Description description) => description
      .add('0x${argb.toRadixString(16)} $style ')
      .addDescriptionOf(width);
}
