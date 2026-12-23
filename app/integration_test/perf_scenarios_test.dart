/// Scripted performance scenarios on the real app, with live data: startup,
/// panning and zooming, loop playback, and the transitions (site, product,
/// HD, smoothing, storms, 3D). Each step is a `phase` in the profile
/// (`lib/src/perf.dart`), with its frame times, CPU, memory, requests and
/// spans, and for transitions `ready_ms`: from the action to the new
/// picture (or layer) on screen.
///
/// Run it with `tools/perf.sh` (profile build, `flutter drive`), which writes
/// `build/perf/<label>.json`; see `docs/performance.md`. Settings, by
/// `--dart-define`:
/// * `PERF_SITE` (KTBW): the radar at startup.
/// * `PERF_SITE2` (KMLB): a second radar, switched to and back.
/// * `PERF_LABEL`: names the run in the summary.
/// * `PERF_OUT`: where the trace is written (native); the web sends it to
///   the driver instead.
/// * `PERF_SKIP`: phases to leave out, comma separated (`3d,storms`).
library;

import 'dart:math' as math;

import 'package:darxen/main.dart';
import 'package:darxen/src/app_prefs.dart';
import 'package:darxen/src/hd_policy.dart';
import 'package:darxen/src/perf.dart';
import 'package:darxen/src/rust/api/annotation.dart';
import 'package:darxen/src/rust/api/products.dart';
import 'package:darxen/src/rust/frb_generated.dart';
import 'package:darxen/src/site_status.dart';
import 'package:darxen/src/storm3d_feed.dart';
import 'package:darxen/src/storm_feed.dart';
import 'package:darxen/src/warning_feed.dart';
import 'package:darxen/widgets/radar_viewport.dart' show viewMatrix;
import 'package:darxen/widgets/radar_loop.dart';
import 'package:darxen/widgets/radar_source_controller.dart';
import 'package:darxen/widgets/radar_view.dart';
import 'package:flutter/foundation.dart' show kIsWeb;
import 'package:flutter/scheduler.dart' show SchedulerBinding;
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:material_ui/material_ui.dart';

const _site = String.fromEnvironment('PERF_SITE', defaultValue: 'KTBW');
const _site2 = String.fromEnvironment('PERF_SITE2', defaultValue: 'KMLB');
const _label = String.fromEnvironment('PERF_LABEL');
const _out = String.fromEnvironment('PERF_OUT');
const _skip = String.fromEnvironment('PERF_SKIP');

final _skipped = {for (final s in _skip.split(',')) s.trim()}..remove('');

/// Real time passes (the binding draws frames as the engine asks).
Future<void> _sleep(int ms) => Future<void>.delayed(Duration(milliseconds: ms));

/// Waits until [ready], polling every 16 ms; returns the ms waited, or null
/// after [timeoutMs].
Future<double?> _until(bool Function() ready, {int timeoutMs = 30000}) async {
  final start = Perf.nowUs();
  while (!ready()) {
    if (Perf.nowUs() - start > timeoutMs * 1000) return null;
    await _sleep(16);
  }
  return (Perf.nowUs() - start) / 1000;
}

/// Whether a radar sweep other than the one on screen at [sinceUs] has been
/// painted since.
bool _newPicture(int sinceUs) =>
    Perf.recent(sinceUs).any((e) => e.name == 'paint_new_sweep');

void main() {
  final binding = IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  // Frames only when the app asks for them, as in the app itself: loops
  // play and animations run without the test pumping, and the test's own
  // pumps draw nothing. (`fullyLive` draws about 30 frames a second while
  // the app is idle, at a cost the app never pays.)
  binding.framePolicy = LiveTestWidgetsFlutterBindingFramePolicy.benchmarkLive;

  setUpAll(() async {
    Perf.enabled = true;
    Perf.boot();
    await Perf.span('startup', 'rust.init', RustLib.init);
    Perf.start();
  });

  testWidgets(
    'performance scenarios',
    timeout: const Timeout(Duration(minutes: 15)),
    (tester) async {
      Future<void> phase(
        String name,
        Future<Map<String, Object?>> Function() body,
      ) async {
        if (_skipped.contains(name) ||
            _skipped.contains(name.split('.').first)) {
          return;
        }
        final span = Perf.begin('phase', name);
        Map<String, Object?> result;
        try {
          result = await body();
        } catch (error) {
          result = {'error': '$error'};
        }
        span.end(result);
        // ignore: avoid_print
        print('phase $name: $result');
        // Let the step's tail (uploads, the last frames) settle apart.
        await _sleep(500);
      }

      final config = ValueNotifier(defaultAnnotationConfig());
      final storms = StormLayer();
      final storm3d = Storm3DLayer();
      final warnings = WarningLayer(WarningFeed(store: RustWarningStore()));
      final siteStatus = SiteStatusFeed(
        api: kIsWeb ? WebSiteStatusApi() : const NativeSiteStatusApi(),
      );
      // The choices in memory: the run starts at the same radar and product
      // whatever the app last showed, and leaves the real ones alone.
      final prefs = AppPrefs(
        MemoryStore({'v1.site': _site, 'v1.product': 'N0B'}),
      );

      RadarSourceController sources() =>
          tester.state<RadarHomeState>(find.byType(RadarHome)).sources!;
      RadarLoopViewState loop() =>
          tester.state<RadarLoopViewState>(find.byType(RadarLoopView));

      /// The whole loop is decoded: as many frames as asked for (a cold
      /// source shows its newest scan first, then backfills), each ready.
      bool loopReady() {
        final active = sources().active;
        if (active == null || active.frames.length < active.frameCount) {
          return false;
        }
        final cache = loop().sweeps;
        return active.frames.every((f) => cache.isReady(f.path));
      }

      RadarPainter? painter() => tester
          .widgetList<CustomPaint>(find.byType(CustomPaint))
          .map((p) => p.painter)
          .whereType<RadarPainter>()
          .firstOrNull;

      /// A transition: [act], then the time to the new picture and to every
      /// frame of the loop decoded.
      Future<Map<String, Object?>> transition(void Function() act) async {
        final since = Perf.nowUs();
        act();
        final picture = await _until(() => _newPicture(since));
        final all = await _until(loopReady);
        return {
          'ready_ms': picture,
          // From the action, like ready_ms.
          'loop_ready_ms': all == null ? null : (Perf.nowUs() - since) / 1000,
          'frames': sources().active?.frames.length,
        };
      }

      await phase('startup', () async {
        final since = Perf.nowUs();
        await tester.pumpWidget(
          DarxenApp(
            config: config,
            warnings: warnings,
            storms: storms,
            storm3d: storm3d,
            siteStatus: siteStatus,
            prefs: prefs,
            hdPolicy: HdPolicy.forPlatform(),
          ),
        );
        final picture = await _until(
          () => _newPicture(since),
          timeoutMs: 60000,
        );
        final all = await _until(loopReady, timeoutMs: 60000);
        return {
          'ready_ms': picture,
          'loop_ready_ms': all == null ? null : (Perf.nowUs() - since) / 1000,
          'frames': sources().active?.frames.length,
          'site': _site,
          'view':
              '${tester.view.physicalSize.width.round()}x'
              '${tester.view.physicalSize.height.round()}',
        };
      });

      // Whether anything animates while nothing happens: tickers running
      // (an app animation) ask for every frame.
      Future<Map<String, Object?>> idle() async {
        var animating = 0;
        for (var i = 0; i < 30; i++) {
          await _sleep(100);
          animating = math.max(
            animating,
            SchedulerBinding.instance.transientCallbackCount,
          );
        }
        // The widgets that can animate (hold a ticker), to find who asks
        // for frames when something does.
        final tickers = <String>{
          for (final e in find.byWidgetPredicate((_) => true).evaluate())
            if (e is StatefulElement && e.state is TickerProvider)
              '${e.state.runtimeType}',
        }.toList()..sort();
        return {
          'max_transient_callbacks': animating,
          'ticker_states': tickers.join(' '),
        };
      }

      await phase('idle', idle);

      final center = tester.getCenter(find.byType(RadarHome));
      Future<Map<String, Object?>> drag({int steps = 120}) async {
        final gesture = await tester.startGesture(center);
        for (var i = 0; i < steps; i++) {
          // Out and back, a figure a user might trace.
          final dir = (i ~/ 30).isEven ? 1.0 : -1.0;
          await gesture.moveBy(Offset(6 * dir, 3 * dir));
          // A mouse reports about every 16 ms.
          await _sleep(16);
        }
        await gesture.up();
        return {'steps': steps};
      }

      await phase('pan_2d', drag);

      await phase('zoom_2d', () async {
        final controller = painter()?.view;
        if (controller is! TransformationController) {
          return {'error': 'no transformation controller'};
        }
        final start = controller.value.clone();
        for (var i = 0; i <= 120; i++) {
          // In to 6×, then out again.
          final t = i <= 60 ? i / 60 : (120 - i) / 60;
          final scale = 1 + 5 * t;
          final size = tester.getSize(find.byType(RadarHome));
          controller.value = viewMatrix(
            scale,
            Offset(size.width / 2 * (1 - scale), size.height / 2 * (1 - scale)),
          );
          await _sleep(16);
        }
        controller.value = start;
        return {'steps': 121};
      });

      await phase('loop_2d', () async {
        final player = loop().player;
        player.play();
        await _sleep(6000);
        player.pause();
        return {'frames': player.length};
      });

      await phase(
        'product.velocity_cold',
        () => transition(() => sources().selectProduct(Family.velocity)),
      );
      await phase(
        'product.reflectivity_hot',
        () => transition(() => sources().previousProduct()),
      );
      await phase(
        'product.cc_cold',
        () => transition(
          () => sources().selectProduct(Family.correlationCoefficient),
        ),
      );
      await phase(
        'product.reflectivity_hot2',
        () => transition(() => sources().previousProduct()),
      );

      await phase('hd.off', () => transition(() => sources().setHd(false)));
      await phase('hd.on', () => transition(() => sources().setHd(true)));

      Future<Map<String, Object?>> repaintOnly(void Function() act) async {
        final since = Perf.nowUs();
        act();
        await _sleep(1500);
        final frames = Perf.recent(since).length;
        return {'dart_events': frames};
      }

      await phase(
        'smooth.toggle',
        () => repaintOnly(() => sources().toggleSmooth()),
      );
      await phase(
        'smooth.toggle_back',
        () => repaintOnly(() => sources().toggleSmooth()),
      );

      Future<Map<String, Object?>> stormToggle() async {
        storms.toggle();
        if (!storms.visible) {
          await _sleep(1500);
          return {'visible': false};
        }
        final ready = await _until(() => storms.volumes.isNotEmpty);
        await _sleep(1000);
        return {
          'visible': true,
          'ready_ms': ready,
          'volumes': storms.volumes.length,
        };
      }

      await phase('storms.on_cold', stormToggle);
      await phase('storms.pan', drag);
      await phase('storms.off', stormToggle);
      await phase('storms.on_hot', stormToggle);
      await phase('storms.off2', stormToggle);

      await phase('3d.on', () async {
        storm3d.toggle();
        final ready = await _until(
          () => storm3d.volumes.isNotEmpty || storm3d.volume != null,
          timeoutMs: 60000,
        );
        await _sleep(1000);
        return {
          'ready_ms': ready,
          'mode': storm3d.mode.name,
          'shown': storm3d.shown,
        };
      });
      await phase('3d.rotate', drag);
      await phase('3d.loop', () async {
        final player = loop().player;
        player.play();
        await _sleep(6000);
        player.pause();
        return {};
      });
      await phase('3d.off', () async {
        storm3d.toggle();
        await _sleep(1500);
        return {};
      });

      await phase(
        'site.second',
        () => transition(() => sources().selectSite(_site2)),
      );
      await phase('site.second_pan', drag);
      await phase(
        'site.back',
        () => transition(() => sources().selectSite(_site)),
      );

      await phase('idle_end', idle);

      final export = Perf.export(label: _label);
      if (!kIsWeb && _out.isNotEmpty) {
        await Perf.dump(_out);
        binding.reportData = {'summary': export['summary'], 'written': _out};
      } else {
        binding.reportData = export;
      }
      Perf.stop();
      await tester.pumpWidget(const SizedBox());
      siteStatus.dispose();
    },
  );
}
