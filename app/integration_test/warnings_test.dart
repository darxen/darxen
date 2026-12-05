import 'dart:convert';
import 'dart:io';

import 'package:darxen/src/rust/api/annotation.dart';
import 'package:darxen/src/rust/frb_generated.dart';
import 'package:darxen/src/warning_feed.dart';
import 'package:darxen/widgets/radar_geometry.dart';
import 'package:darxen/widgets/radar_info_overlay.dart';
import 'package:darxen/widgets/radar_viewport.dart';
import 'package:darxen/widgets/warning_painter.dart';
import 'package:flutter/gestures.dart' show kDoubleTapTimeout;
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:http/http.dart' as http;
import 'package:http/testing.dart';
import 'package:integration_test/integration_test.dart';
import 'package:material_ui/material_ui.dart';

/// KTBW, 2022-09-18 18:48:32Z.
const _p94Fixture = '../crates/darxen_core/tests/fixtures/p94r0-sample.sn';
const _side = 600.0;

/// An NWS alerts page around KTBW at the fixture's time: a tornado warning
/// in effect (issued 18:40Z) east of the radar, and a severe thunderstorm
/// warning issued after the scan (19:00Z), which the frame must not show.
String _alerts() {
  Map<String, Object?> feature(
    String vtec,
    String event,
    String sent,
    List<List<double>> ring,
  ) => {
    'type': 'Feature',
    'geometry': {
      'type': 'Polygon',
      'coordinates': [ring],
    },
    'properties': {
      'sent': sent,
      'event': event,
      'senderName': 'NWS Tampa Bay Ruskin FL',
      'headline': '$event issued by NWS Tampa Bay Ruskin FL',
      'description': 'A test warning near Plant City.',
      'parameters': {
        'VTEC': [vtec],
        'tornadoDetection': ['RADAR INDICATED'],
        'eventMotionDescription': [
          '2022-09-18T18:40:00-00:00...storm...250DEG...20KT...27.95,-82.10',
        ],
      },
    },
  };
  return jsonEncode({
    'type': 'FeatureCollection',
    'features': [
      feature(
        '/O.NEW.KTBW.TO.W.0001.220918T1840Z-220918T1930Z/',
        'Tornado Warning',
        '2022-09-18T18:40:00Z',
        [
          [-82.20, 27.85],
          [-81.95, 27.85],
          [-81.95, 28.05],
          [-82.20, 28.05],
          [-82.20, 27.85],
        ],
      ),
      feature(
        '/O.NEW.KTBW.SV.W.0002.220918T1900Z-220918T1945Z/',
        'Severe Thunderstorm Warning',
        '2022-09-18T19:00:00Z',
        [
          [-82.80, 27.40],
          [-82.60, 27.40],
          [-82.60, 27.55],
          [-82.80, 27.55],
          [-82.80, 27.40],
        ],
      ),
    ],
  });
}

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  setUpAll(() async => RustLib.init());

  testWidgets(
    'warnings in effect at the frame time draw, open on a tap, and hide with W',
    (tester) async {
      final store = RustWarningStore();
      await tester.runAsync(() => store.ingestNws(_alerts()));
      final layer = WarningLayer(
        WarningFeed(
          store: store,
          client: MockClient((_) async => http.Response('{}', 500)),
        ),
      );
      addTearDown(layer.dispose);
      final controller = TransformationController();
      addTearDown(controller.dispose);
      String? summary;
      await tester.pumpWidget(
        MaterialApp(
          home: WarningScope(
            layer: layer,
            child: RadarInfoShortcuts(
              config: ValueNotifier(defaultAnnotationConfig()),
              child: Center(
                child: SizedBox(
                  width: _side,
                  height: _side,
                  child: RadarViewport(
                    key: const Key('viewport'),
                    filePath: File(_p94Fixture).absolute.path,
                    controller: controller,
                    sites: null,
                    onWarningSummary: (s) => summary = s,
                  ),
                ),
              ),
            ),
          ),
        ),
      );
      final warnings = find.byWidgetPredicate(
        (w) => w is CustomPaint && w.painter is WarningPainter,
      );
      for (var i = 0; i < 400 && warnings.evaluate().isEmpty; i++) {
        await tester.runAsync(
          () => Future<void>.delayed(const Duration(milliseconds: 25)),
        );
        await tester.pump();
      }
      await tester.pump();
      final painter =
          tester.widget<CustomPaint>(warnings).painter! as WarningPainter;
      expect(painter.shapes.map((s) => s.key), [
        'KTBW.TO.W.0001.2022',
      ], reason: 'the severe warning came later');
      final tornado = painter.shapes.single;
      expect((tornado.color, tornado.widthPx), (0xFFFF2020, 2.5));
      expect(summary, '1 tornado');

      // The ring's centre on screen.
      final ring = tornado.ringKm;
      var (cx, cy) = (0.0, 0.0);
      for (var i = 0; i < ring.length - 2; i += 2) {
        cx += ring[i];
        cy += ring[i + 1];
      }
      final n = (ring.length - 2) / 2;
      final viewport = find.byKey(const Key('viewport'));
      final geometry = RadarGeometry.fromView(
        tester.getSize(viewport),
        painter.maxRangeKm,
        controller.value,
      );
      final inside =
          tester.getTopLeft(viewport) + geometry.kmToScreen(cx / n, cy / n);
      expect(cx / n, greaterThan(20), reason: 'east of the radar');

      await _tap(tester, inside);
      expect(find.byKey(const Key('warningDetails')), findsOneWidget);
      expect(
        find.text('Tornado Warning issued by NWS Tampa Bay Ruskin FL'),
        findsOneWidget,
      );
      expect(find.text('moving ENE at 23 mph'), findsOneWidget);
      expect(find.text('Tornado: radar indicated'), findsOneWidget);
      Navigator.of(tester.element(find.byKey(const Key('warningDetails'))))
          .pop();
      await tester.pumpAndSettle();

      // West of the radar, over the bay: no warning there.
      await _tap(
        tester,
        tester.getTopLeft(viewport) + geometry.kmToScreen(-cx / n, cy / n),
      );
      expect(find.byKey(const Key('warningDetails')), findsNothing);

      await tester.sendKeyEvent(LogicalKeyboardKey.keyW);
      await tester.pumpAndSettle();
      expect(warnings, findsNothing, reason: 'W hides the layer');
      expect(summary, isNull);
      await _tap(tester, inside);
      expect(
        find.byKey(const Key('warningDetails')),
        findsNothing,
        reason: 'a hidden warning is not tappable',
      );

      await tester.sendKeyEvent(LogicalKeyboardKey.keyW);
      await tester.pumpAndSettle();
      expect(warnings, findsOneWidget);
      expect(summary, '1 tornado');
    },
  );
}

/// A single tap: the viewport's double-tap reset holds it until the
/// double-tap timeout has passed.
Future<void> _tap(WidgetTester tester, Offset at) async {
  await tester.tapAt(at);
  await tester.pump(kDoubleTapTimeout + const Duration(milliseconds: 50));
  await tester.pumpAndSettle();
}
