import 'package:darxen/src/app_prefs.dart';
import 'package:darxen/src/car_app.dart';
import 'package:darxen/src/location_service.dart';
import 'package:darxen/src/rust/api/annotation.dart';
import 'package:darxen/src/rust/api/live.dart';
import 'package:darxen/src/rust/frb_generated.dart';
import 'package:darxen/src/startup_controller.dart';
import 'package:darxen/widgets/live_radar.dart';
import 'package:darxen/widgets/loop_control_bar.dart';
import 'package:darxen/widgets/radar_info_overlay.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:material_ui/material_ui.dart';

import '../test/fake_catalog.dart';
import '../test/fake_startup.dart';
import '../test/site_switch_test.dart' show FakeSources;

/// Every `mock://` path decodes to the mock sweep (KTBW, 0.5°).
/// Four scans 5 min apart, the newest 2 min old: a radar still scanning
/// (an older one adds "No recent scans" to the status corner).
final _frames = [
  for (var i = 0; i < 4; i++)
    LiveFrameInfo(
      path: 'mock://car$i',
      scanTimeEpoch:
          DateTime.now().millisecondsSinceEpoch ~/ 1000 - 120 - 300 * (3 - i),
      seq: i,
      cut: FrameCut.unknown,
      sailsIndex: 0,
    ),
];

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

  testWidgets(
    "the car display: the radar's corners inside the visible area, and the loop button",
    (tester) async {
      tester.view.physicalSize = const Size(1600, 800);
      tester.view.devicePixelRatio = 2;
      addTearDown(tester.view.reset);
      final states = <Map<Object?, Object?>>[];
      tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
        carChannel,
        (call) async {
          if (call.method == 'state')
            states.add(call.arguments as Map<Object?, Object?>);
          return null;
        },
      );
      addTearDown(
        () => tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
          carChannel,
          null,
        ),
      );
      Future<void> host(
        String method, [
        Map<String, Object> args = const {},
      ]) async {
        await tester.binding.defaultBinaryMessenger.handlePlatformMessage(
          carChannel.name,
          carChannel.codec.encodeMethodCall(MethodCall(method, args)),
          (_) {},
        );
        await tester.pump();
      }

      final fakes = FakeSources();
      final car = CarController(
        startup: StartupController(
          prefs: AppPrefs(
            MemoryStore({'v1.site': 'KTBW', 'v1.product': 'N0Q'}),
          ),
          location: FakeLocationService(
            statusValue: LocationStatus.unsupported,
          ),
          directory: FakeSiteDirectory(),
          open: fakes.open,
          uriForSite: FakeSources.uriFor,
          catalog: FakeCatalog(),
        ),
      );
      addTearDown(car.dispose);
      final config = ValueNotifier(
        defaultAnnotationConfig().copyWith(time: TimeDisplay.utc),
      );
      await tester.pumpWidget(CarRadarApp(controller: car, config: config));
      await car.start();
      await tester.pump();
      await fakes.send(tester, 'live://KTBW/N0Q', _frames);
      await _waitUntil(
        tester,
        () => find.byType(RadarInfoOverlay).evaluate().isNotEmpty,
      );
      expect(find.byType(LoopControlBar), findsNothing);

      // The host's rail (left 200 px) and status bar (top 60 px) cover the
      // map; the overlay's corners move inside, the map stays full size.
      final overlay = find.byType(RadarInfoOverlay);
      expect(tester.getRect(overlay), const Rect.fromLTWH(0, 0, 800, 400));
      await host('onVisibleAreaChanged', {
        'left': 200,
        'top': 60,
        'right': 1600,
        'bottom': 800,
      });
      await tester.pump();
      expect(
        tester.widget<RadarInfoOverlay>(overlay).insets,
        const EdgeInsets.fromLTRB(100, 30, 0, 0),
      );
      // The site block (the first), and the legend under it.
      expect(
        tester.getRect(find.byType(InfoBlock).first).topLeft,
        const Offset(100 + kInfoMargin, 30 + kInfoMargin),
      );
      expect(tester.getRect(find.byType(RadarLegend)).left, 100 + kInfoMargin);
      expect(
        tester.getRect(find.byType(CustomPaint).first).width,
        800,
        reason: 'the map is not inset',
      );

      // The car's profile, the compact HUD: a card in the top-left corner
      // (left 816 px) leaves the legend at the left edge. On the newest scan
      // there is no status pill (the card has its time).
      config.value = carAnnotationConfig(config.value);
      await host('onVisibleAreaChanged', {
        'left': 816,
        'top': 0,
        'right': 1440,
        'bottom': 800,
      });
      await tester.pump();
      expect(find.byType(InfoBlock), findsNothing, reason: 'no blocks');
      final legend = tester.getRect(find.byType(RadarLegend));
      expect(legend.left, kInfoMargin);
      expect(legend.bottom, 400 - kInfoMargin);
      // An older scan: the pill, with the loop position, sits left of the
      // map buttons (right 1440 px).
      car.player!.step(-1);
      await tester.pump();
      expect(find.byType(InfoBlock), findsOneWidget, reason: 'the pill');
      final pill = tester.getRect(find.byKey(const Key('compactStatus')));
      expect(pill.right, 720 - kInfoMargin);
      expect(pill.bottom, 400 - kInfoMargin);
      expect(
        tester
            .widget<Text>(
              find.descendant(
                of: find.byKey(const Key('compactStatus')),
                matching: find.byType(Text),
              ),
            )
            .data,
        allOf(
          startsWith('${_frames.length - 1}/${_frames.length} · '),
          isNot(contains('Next update')),
        ),
      );
      car.player!.last();
      await tester.pump();
      expect(find.byType(InfoBlock), findsNothing, reason: 'newest again');
      await host('onVisibleAreaChanged', {
        'left': 200,
        'top': 60,
        'right': 1600,
        'bottom': 800,
      });

      // The loop button plays, then goes back to the newest scan.
      await host('toggleLoop');
      expect(car.player!.playing, isTrue);
      expect(states.last['playing'], isTrue);
      await tester.pump(const Duration(milliseconds: 300));
      await host('toggleLoop');
      expect(car.player!.playing, isFalse);
      expect(car.player!.index, _frames.length - 1);
      expect(states.last['playing'], isFalse);

      // A radar's marker: once the new radar has frames the display follows
      // it at once (the old radar's controller is disposed), and the host's
      // next visible area rebuilds the overlay without an error.
      final sources = car.startup.sources!;
      sources.selectSite('KJAX');
      await tester.pump();
      expect(
        states.last['site'],
        'KJAX',
        reason: 'the buttons relabel straight away',
      );
      await fakes.send(tester, 'live://KJAX/N0Q', _frames);
      await _waitUntil(tester, () => sources.switchingTo == null);
      await tester.pump();
      LiveRadarViewport viewport() =>
          tester.widget<LiveRadarViewport>(find.byType(LiveRadarViewport));
      expect(viewport().controller, same(sources.active));
      expect(fakes.disposed, contains('live://KTBW/N0Q'));
      await host('onVisibleAreaChanged', {
        'left': 200,
        'top': 120,
        'right': 1400,
        'bottom': 800,
      });
      await tester.pump(const Duration(seconds: 1));
      expect(find.byType(ErrorWidget), findsNothing);
    },
  );
}
