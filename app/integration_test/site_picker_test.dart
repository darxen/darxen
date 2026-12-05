import 'package:darxen/src/rust/api/sites.dart';
import 'package:darxen/src/rust/frb_generated.dart';
import 'package:darxen/widgets/overlay_painter.dart';
import 'package:darxen/widgets/radar_geometry.dart';
import 'package:darxen/widgets/radar_view.dart';
import 'package:darxen/widgets/radar_viewport.dart';
import 'package:darxen/widgets/site_layer.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';

class RecordingPicker extends ChangeNotifier implements SitePicker {
  final selected = <String>[];

  @override
  bool sitesVisible = true;

  @override
  String? selectedSite = 'KTBW';

  @override
  void selectSite(String icao) => selected.add(icao);

  @override
  void toggleSites() {
    sitesVisible = !sitesVisible;
    notifyListeners();
  }
}

Future<void> _waitUntil(WidgetTester tester, bool Function() condition) async {
  for (var i = 0; i < 400 && !condition(); i++) {
    await tester.runAsync(
      () => Future<void>.delayed(const Duration(milliseconds: 25)),
    );
    await tester.pump();
  }
  expect(condition(), isTrue, reason: 'condition never became true');
}

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  setUpAll(() async => RustLib.init());

  test('unproject round-trips the bridge projection to within 1e-6°', () {
    final sites = radarSites();
    final tbw = sites.firstWhere((s) => s.icao == 'KTBW');
    for (final s in sites.where(
      (s) => ['KTLX', 'TTPA', 'KJAX', 'PHKI'].contains(s.icao),
    )) {
      final (x, y) = projectPoint(
        siteLat: tbw.latDeg,
        siteLon: tbw.lonDeg,
        lat: s.latDeg,
        lon: s.lonDeg,
      );
      final back = unproject(
        siteLat: tbw.latDeg,
        siteLon: tbw.lonDeg,
        xKm: x,
        yKm: y,
      );
      expect(back.latDeg, closeTo(s.latDeg, 1e-6), reason: s.icao);
      expect(back.lonDeg, closeTo(s.lonDeg, 1e-6), reason: s.icao);
      expect(
        nearestSite(lat: back.latDeg, lon: back.lonDeg, maxKm: 1),
        sites.indexOf(s),
      );
    }
  });

  testWidgets(
    'clicking KTLX on a KTBW view selects it; hovering shows its tooltip',
    (tester) async {
      final picker = RecordingPicker();
      final view = TransformationController(
        viewMatrix(0.25, const Offset(150, 150)),
      );
      addTearDown(view.dispose);
      Widget host(String path) => Directionality(
        textDirection: TextDirection.ltr,
        child: SitePickerScope(
          picker: picker,
          child: Align(
            alignment: Alignment.topLeft,
            child: SizedBox(
              width: 400,
              height: 400,
              child: RadarViewport(filePath: path, controller: view),
            ),
          ),
        ),
      );
      await tester.pumpWidget(host('mock://'));
      RadarPainter? radar() => tester
          .widgetList<CustomPaint>(find.byType(CustomPaint))
          .map((p) => p.painter)
          .whereType<RadarPainter>()
          .firstOrNull;
      await _waitUntil(
        tester,
        () =>
            radar() != null &&
            tester
                .widgetList<CustomPaint>(find.byType(CustomPaint))
                .any((p) => p.painter is SitePainter),
      );

      final frame = radar()!.sweep.frame;
      final sites = radarSites();
      final tlx = sites.indexWhere((s) => s.icao == 'KTLX');
      final km = projectSites(siteLat: frame.siteLat, siteLon: frame.siteLon);
      final geometry = RadarGeometry.fromView(
        const Size(400, 400),
        frame.maxRangeKm,
        view.value,
      );
      final pip = geometry.kmToScreen(km[2 * tlx], km[2 * tlx + 1]);
      expect(
        (Offset.zero & const Size(400, 400)).contains(pip),
        isTrue,
        reason: 'KTLX is in view: $pip',
      );

      final mapState = tester.state(find.byType(RadarView));
      final mouse = await tester.createGesture(kind: PointerDeviceKind.mouse);
      addTearDown(mouse.removePointer);
      await mouse.addPointer(location: Offset.zero);
      await mouse.moveTo(pip);
      await tester.pump();
      final tooltip = find.descendant(
        of: find.byKey(const Key('siteTooltip')),
        matching: find.byType(Text),
      );
      expect(
        tester.widget<Text>(tooltip.first).data,
        'KTLX · Oklahoma City, OK · WSR-88D',
      );
      expect(
        tester.widget<Text>(tooltip.last).data,
        matches(RegExp(r'^35\.\d\d°N 97\.\d\d°W$')),
      );
      expect(
        tester.state(find.byType(RadarView)),
        same(mapState),
        reason: 'the tooltip must not remount the map',
      );
      expect(
        tester
            .widgetList<CustomPaint>(find.byType(CustomPaint))
            .any((p) => p.painter is OverlayPainter),
        isTrue,
        reason: 'the map stays drawn under the tooltip',
      );

      // The next loop frame from the same radar keeps the tooltip and the
      // hovered label's underline.
      final firstSweep = radar()!.sweep;
      await tester.pumpWidget(host('mock://next'));
      await _waitUntil(tester, () => !identical(radar()?.sweep, firstSweep));
      await tester.pump();
      expect(
        find.byKey(const Key('siteTooltip')),
        findsOneWidget,
        reason: 'a new frame keeps the tooltip',
      );
      final painter = tester
          .widgetList<CustomPaint>(find.byType(CustomPaint))
          .map((p) => p.painter)
          .whereType<SitePainter>()
          .single;
      expect(painter.interaction!.hovered, tlx);

      await mouse.moveTo(geometry.kmToScreen(-300, -400)); // the open Gulf
      await tester.pump();
      expect(find.byKey(const Key('siteTooltip')), findsNothing);
      expect(tester.state(find.byType(RadarView)), same(mapState));
      await mouse.moveTo(pip);
      await tester.pump();

      await tester.tapAt(pip);
      await tester.pump(kDoubleTapTimeout + const Duration(milliseconds: 20));
      expect(picker.selected, ['KTLX']);

      // The radar's own site is already selected: clicking it does nothing.
      await tester.tapAt(geometry.kmToScreen(0, 0));
      await tester.pump(kDoubleTapTimeout + const Duration(milliseconds: 20));
      expect(picker.selected, ['KTLX']);

      // Hidden sites cannot be clicked.
      picker.toggleSites();
      await tester.pump();
      expect(
        tester
            .widgetList<CustomPaint>(find.byType(CustomPaint))
            .any((p) => p.painter is SitePainter),
        isFalse,
      );
      await tester.tapAt(pip);
      await tester.pump(kDoubleTapTimeout + const Duration(milliseconds: 20));
      expect(picker.selected, ['KTLX']);
      await tester.pumpWidget(const SizedBox());
    },
  );
}
