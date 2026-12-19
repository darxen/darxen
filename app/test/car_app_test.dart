import 'package:darxen/src/app_prefs.dart';
import 'package:darxen/src/car_app.dart';

import 'dart:typed_data';

import 'package:darxen/src/location_service.dart';
import 'package:darxen/src/rust/api/annotation.dart';
import 'package:darxen/src/rust/api/products.dart';
import 'package:darxen/src/startup_controller.dart';
import 'package:darxen/widgets/live_radar.dart';
import 'package:darxen/widgets/loop_control_bar.dart';
import 'package:darxen/widgets/product_toolbar.dart';
import 'package:darxen/widgets/radar_info_overlay.dart';
import 'package:darxen/widgets/radar_viewport.dart';
import 'package:darxen/widgets/site_layer.dart' show SitePickerScope;
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';

import 'fake_catalog.dart';
import 'fake_startup.dart';
import 'site_switch_test.dart' show FakeSources;
import 'startup_controller_test.dart' show jacksonville, tampa;
import 'live_radar_controller_test.dart' show testAnnotationConfig;
import 'radar_info_overlay_test.dart' show est;
import 'radar_loop_player_test.dart' show window;

/// A remembered KTBW, chosen by location, opted in and granted.
const ktbw = {
  'v1.site': 'KTBW',
  'v1.product': 'N0Q',
  'v1.siteChosenBy': 'location',
  'v1.locationOptIn': 'yes',
};

/// A drawn scan's header: reflectivity at [elevationDeg].
FrameInfo scanHeader(int epoch, {double? maxDbz, double elevationDeg = 0.5}) =>
    FrameInfo(
      siteIcao: 'KTBW',
      productCode: 94,
      vcp: 215,
      operationalMode: 2,
      elevationDeg: elevationDeg,
      volumeScanEpoch: epoch,
      volumeScanNumber: 1,
      elevationNumber: 1,
      radarHeightFt: 122,
      maxDbz: maxDbz,
      scaleKind: ScaleKind.linear,
      scaleA: -32,
      scaleB: 0.5,
      scaleC: 0,
      scaleD: 0,
      scaleFlag: false,
      scaleFirstLevel: 0,
      scaleLastLevel: 0,
      scaleCodes: Uint16List(0),
    );

void main() {
  late FakeSources fakes;
  late FakeLocationService location;
  late CarController car;

  /// What Dart told the car screen, newest last.
  late List<Map<Object?, Object?>> states;

  Future<void> settle(WidgetTester tester) async {
    for (var i = 0; i < 4; i++) {
      await tester.pump();
    }
  }

  /// The car display: 1600×800 physical pixels at 2×.
  Future<void> boot(
    WidgetTester tester, {
    Map<String, String> saved = ktbw,
    FakeLocationService? loc,
  }) async {
    tester.view.physicalSize = const Size(1600, 800);
    tester.view.devicePixelRatio = 2;
    addTearDown(tester.view.reset);
    states = [];
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(carChannel, (
      call,
    ) async {
      if (call.method == 'state')
        states.add(call.arguments as Map<Object?, Object?>);
      return null;
    });
    addTearDown(
      () => tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
        carChannel,
        null,
      ),
    );
    fakes = FakeSources();
    location =
        loc ??
        FakeLocationService(statusValue: LocationStatus.granted, fix: tampa);
    car = CarController(
      startup: StartupController(
        prefs: AppPrefs(MemoryStore({...saved})),
        location: location,
        directory: FakeSiteDirectory(),
        open: fakes.open,
        uriForSite: FakeSources.uriFor,
        catalog: FakeCatalog(),
      ),
      localZone: est,
    );
    addTearDown(car.dispose);
    await tester.pumpWidget(
      CarRadarApp(controller: car, config: ValueNotifier(testAnnotationConfig)),
    );
    await car.start();
    await settle(tester);
  }

  /// The car screen calling Dart, as `DarxenCarScreen.send` does.
  Future<void> host(
    WidgetTester tester,
    String method, [
    Map<String, Object> args = const {},
  ]) async {
    await tester.binding.defaultBinaryMessenger.handlePlatformMessage(
      carChannel.name,
      carChannel.codec.encodeMethodCall(MethodCall(method, args)),
      (_) {},
    );
    await settle(tester);
  }

  testWidgets(
    'the radar fills the car display, without the toolbar or loop bar',
    (tester) async {
      await boot(tester);
      expect(fakes.opened.map((o) => o.$1), ['live://KTBW/N0Q']);
      expect(find.byType(LiveRadarViewport), findsOneWidget);
      expect(find.byType(ProductToolbar), findsNothing);
      expect(find.byType(LoopControlBar), findsNothing);
      expect(find.text('Loading KTBW N0Q…'), findsOneWidget);
      // The host's taps reach the map: a radar's marker switches to it.
      final picker = tester.widget<SitePickerScope>(
        find.byType(SitePickerScope),
      );
      expect(picker.notifier, same(car.picker));
      expect(states.last, {
        'site': 'KTBW',
        'product': 'Reflectivity',
        'playing': false,
        'message': null,
        'summary': 'KTBW · Reflectivity',
        'detail': null,
      });
      expect(location.currents, 1, reason: 'the dot: a background fix');
    },
  );

  test('the car profile: the compact HUD in local time', () {
    final config = carAnnotationConfig(
      testAnnotationConfig.copyWith(time: TimeDisplay.utc),
    );
    expect(config.compactHud, isTrue);
    expect(
      (
        config.showSite,
        config.showTimes,
        config.showProduct,
        config.showLegend,
      ),
      (false, false, false, true),
    );
    expect(config.time, TimeDisplay.local);
  });

  testWidgets("the card: the radar, its tilt and the newest scan", (
    tester,
  ) async {
    await boot(tester);
    // Frames without the display (its loop needs Rust).
    await tester.pumpWidget(const SizedBox());
    final frames = window(0, 3);
    await fakes.send(tester, 'live://KTBW/N0Q', frames);
    await settle(tester);
    // The newest scan's time before any is drawn: 16:15 UTC, 11:15 AM EST.
    expect(car.state['detail'], '11:15 AM');
    car.noteFrame(scanHeader(frames.last.scanTimeEpoch, maxDbz: 40.4));
    expect(states.last['summary'], 'KTBW · Reflectivity 0.5°');
    expect(states.last['detail'], '11:15 AM · max 40 dBZ');
    // An older loop frame drawn afterwards leaves the card alone.
    final sent = states.length;
    car.noteFrame(scanHeader(frames.first.scanTimeEpoch, maxDbz: 20));
    expect(states.length, sent);
  });

  testWidgets('a radar picked on the car screen holds until the car moves on', (
    tester,
  ) async {
    await boot(tester);
    await tester.pumpWidget(
      const SizedBox(),
    ); // frames need Rust on the display
    final sources = car.startup.sources!;
    car.picker.selectSite('KJAX');
    await fakes.send(tester, 'live://KJAX/N0Q', window(0, 3));
    await settle(tester);
    expect(sources.activeSite, 'KJAX');
    expect(car.pickedByHand, isTrue);

    // 10 km on, KTBW is far nearer: held.
    location.fix = const Fix(lat: 28.14, lon: -82.45);
    await car.startup.refreshFix();
    await settle(tester);
    expect(sources.selectedSite, 'KJAX');

    // 85 km from the pick: the nearest radar again.
    location.fix = const Fix(lat: 28.05, lon: -81.6);
    await car.startup.refreshFix();
    await settle(tester);
    expect(sources.selectedSite, 'KTBW');
    expect(car.pickedByHand, isFalse);
  });

  testWidgets('the location button ends a radar picked by hand', (
    tester,
  ) async {
    await boot(tester);
    await tester.pumpWidget(
      const SizedBox(),
    ); // frames need Rust on the display
    final sources = car.startup.sources!;
    car.picker.selectSite('KJAX');
    await fakes.send(tester, 'live://KJAX/N0Q', window(0, 3));
    await settle(tester);
    await host(tester, 'followLocation');
    expect(car.pickedByHand, isFalse);
    expect(sources.selectedSite, 'KTBW');
  });

  testWidgets("the overlay keeps inside the host's visible area", (
    tester,
  ) async {
    await boot(tester);
    InfoInsets insets() => tester.widget<InfoInsets>(find.byType(InfoInsets));
    expect(insets().insets, EdgeInsets.zero);
    // A rail on the left and a status bar on top: physical px, halved.
    await host(tester, 'onVisibleAreaChanged', {
      'left': 200,
      'top': 60,
      'right': 1600,
      'bottom': 780,
    });
    expect(insets().insets, const EdgeInsets.fromLTRB(100, 30, 0, 10));
  });

  testWidgets("the host's scroll, pinch and zoom buttons move the map", (
    tester,
  ) async {
    await boot(tester);
    // A map below the car's commands (no radar file: nothing to load).
    final view = TransformationController();
    await tester.pumpWidget(
      MapCommandScope(
        commands: car.map,
        child: RadarViewport(filePath: null, controller: view),
      ),
    );
    expect(car.map.attached, isTrue);
    double scale() => view.value.entry(0, 0);
    Offset shift() => Offset(view.value.entry(0, 3), view.value.entry(1, 3));

    // A drag left and down (Android reports it reversed): the map follows.
    await host(tester, 'onScroll', {'dx': 40.0, 'dy': -20.0});
    expect(shift(), const Offset(-20, 10));

    // `+` about the centre (800×400 logical): the centre stays put.
    view.value = Matrix4.identity();
    await host(tester, 'zoomBy', {'factor': carZoomStep});
    expect(scale(), closeTo(1.4, 1e-9));
    expect(shift().dx, closeTo(400 - 400 * 1.4, 1e-9));
    expect(shift().dy, closeTo(200 - 200 * 1.4, 1e-9));

    // A pinch about (200, 100) physical: (100, 50) logical stays put.
    view.value = Matrix4.identity();
    await host(tester, 'onScale', {
      'focusX': 200.0,
      'focusY': 100.0,
      'scaleFactor': 2.0,
    });
    expect(scale(), 2);
    expect(shift(), const Offset(-100, -50));

    // A rotary zoom (no focus): about the visible area's centre.
    view.value = Matrix4.identity();
    await host(tester, 'onVisibleAreaChanged', {
      'left': 400,
      'top': 0,
      'right': 1600,
      'bottom': 800,
    });
    await host(tester, 'onScale', {
      'focusX': -1.0,
      'focusY': -1.0,
      'scaleFactor': 2.0,
    });
    expect(
      shift(),
      const Offset(-500, -200),
      reason: '(500, 200) logical stays put',
    );
  });

  testWidgets(
    'the product button cycles the everyday products and relabels itself',
    (tester) async {
      await boot(tester);
      final products = <String?>[];
      for (var i = 0; i < 4; i++) {
        await host(tester, 'cycleProduct');
        products.add(car.startup.sources!.selectedProduct?.family.name);
      }
      expect(products, [
        Family.velocity.name,
        Family.stormRelativeVelocity.name,
        Family.correlationCoefficient.name,
        Family.reflectivity.name,
      ]);
      // Back to reflectivity: the N0Q watch, still shown (no other product
      // had frames yet), is kept.
      expect(fakes.opened.map((o) => o.$1).skip(1), [
        'live://KTBW/N0U',
        'live://KTBW/N0S',
        'live://KTBW/N0C',
      ]);
      expect(
        states.map((s) => s['product']).toSet(),
        containsAll(['Reflectivity', 'Velocity', 'SRV', 'CC']),
      );
    },
  );

  testWidgets('the location button refreshes the fix and centres it', (
    tester,
  ) async {
    await boot(tester);
    final recenters = car.startup.recenterRequests.value;
    location.fix = jacksonville;
    await host(tester, 'followLocation');
    expect(location.currents, 2, reason: 'a fresh fix');
    expect(car.startup.recenterRequests.value, recenters + 1);
    // 300 km on: the nearer radar (location chose KTBW).
    expect(fakes.opened.last.$1, 'live://KJAX/N0Q');
  });

  testWidgets(
    'a nearer radar is followed in the car, even one chosen by hand on the phone',
    (tester) async {
      await boot(
        tester,
        saved: {...ktbw, 'v1.siteChosenBy': 'manual'},
        loc: FakeLocationService(
          statusValue: LocationStatus.granted,
          fix: jacksonville,
        ),
      );
      expect(car.startup.suggestion, isNull, reason: 'taken, not offered');
      expect(fakes.opened.last.$1, 'live://KJAX/N0Q');
    },
  );

  testWidgets(
    'first run in the car: the nearest radar, if the phone was granted location',
    (tester) async {
      await boot(tester, saved: const {});
      expect(fakes.opened.single.$1, 'live://KTBW/N0Q');
      expect(car.message, isNull);
    },
  );

  testWidgets('first run without location: a message, no prompt, no crash', (
    tester,
  ) async {
    await boot(
      tester,
      saved: const {},
      loc: FakeLocationService(statusValue: LocationStatus.denied),
    );
    expect(location.requests, 0, reason: 'the car shows no permission prompt');
    expect(fakes.opened, isEmpty);
    expect(find.text(carNoRadarMessage), findsOneWidget);
    expect(states.last['message'], carNoRadarMessage);
    expect(find.byType(LiveRadarViewport), findsNothing);

    // The location button tries again (and the phone may have said yes since).
    location.statusValue = LocationStatus.granted;
    location.fix = tampa;
    await host(tester, 'followLocation');
    expect(fakes.opened.single.$1, 'live://KTBW/N0Q');
  });

  group('blocked on the phone, then unblocked there', () {
    /// The phone app's engine writing the shared preferences.
    late MemoryStore shared;

    Future<void> bootBlocked(WidgetTester tester) async {
      await boot(
        tester,
        saved: const {},
        loc: FakeLocationService(statusValue: LocationStatus.denied),
      );
      expect(car.message, carNoRadarMessage);
      shared = (car.startup.prefs.store as MemoryStore);
    }

    testWidgets('a radar picked on the phone opens within a recheck', (
      tester,
    ) async {
      await bootBlocked(tester);
      shared.values.addAll({'v1.site': 'KJAX', 'v1.product': 'N0U'});
      await tester.pump(carRecheckEvery);
      await settle(tester);
      expect(fakes.opened.single.$1, 'live://KJAX/N0U');
      expect(car.message, isNull);
      expect(find.text(carNoRadarMessage), findsNothing);
      expect(states.last['message'], isNull);
      expect(states.last['site'], 'KJAX');
      // Nothing left to look for: no more rechecks.
      shared.values['v1.site'] = 'KTBW';
      await tester.pump(carRecheckEvery * 3);
      await settle(tester);
      expect(fakes.opened.length, 1);
    });

    testWidgets('location granted on the phone opens the nearest radar', (
      tester,
    ) async {
      await bootBlocked(tester);
      await tester.pump(carRecheckEvery);
      await settle(tester);
      expect(fakes.opened, isEmpty);
      location.statusValue = LocationStatus.granted;
      location.fix = tampa;
      await tester.pump(carRecheckEvery);
      await settle(tester);
      expect(fakes.opened.single.$1, 'live://KTBW/N0Q');
      expect(car.message, isNull);
    });

    testWidgets('the car screen coming back looks again at once', (
      tester,
    ) async {
      await bootBlocked(tester);
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.hidden);
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.paused);
      shared.values['v1.site'] = 'KJAX';
      await tester.pump(carRecheckEvery);
      await settle(tester);
      expect(fakes.opened, isEmpty, reason: 'off the car screen');
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.hidden);
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.inactive);
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);
      await settle(tester);
      expect(fakes.opened.single.$1, 'live://KJAX/N0Q');
    });
  });
}
