import 'package:darxen/src/rust/api/annotation.dart';
import 'package:darxen/src/rust/frb_generated.dart';
import 'package:darxen/widgets/radar_info_overlay.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';

import '../test/radar_info_overlay_test.dart' show wrapped;

const _p94Fixture = '../crates/darxen_core/tests/fixtures/p94r0-sample.sn';

/// The overlay with Rust's real `annotate_frame` on decoded frames.
void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  setUpAll(() async => RustLib.init());

  Future<ValueNotifier<AnnotationConfig>> pumpViewport(
    WidgetTester tester,
    String path,
  ) async {
    final config = ValueNotifier(
      defaultAnnotationConfig().copyWith(time: TimeDisplay.utc),
    );
    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: Center(
          child: SizedBox(
            width: 600,
            height: 600,
            child: RadarInfoShortcuts(
              config: config,
              child: AnnotatedRadarViewport(filePath: path, config: config),
            ),
          ),
        ),
      ),
    );
    return config;
  }

  testWidgets('the mock frame shows its corner text and legend', (
    tester,
  ) async {
    await pumpViewport(tester, 'mock://');
    await _waitUntil(
      tester,
      () => find.byType(RadarInfoOverlay).evaluate().isNotEmpty,
    );
    expect(find.text(wrapped('MOCK\nVCP 215 · Precip')), findsOneWidget);
    expect(find.text('VT 00:00:00Z\nPT 00:00:30Z\n1970-01-01'), findsOneWidget);
    expect(
      find.text(InfoBlock.breakOnlyAtSeparators('BR 0.5° · max 95 dBZ')),
      findsOneWidget,
    );
    expect(find.text('DBZ'), findsOneWidget);
  });

  testWidgets('the overlay stays put while the map pans and zooms', (
    tester,
  ) async {
    await pumpViewport(tester, _p94Fixture);
    await _waitUntil(
      tester,
      () => find.byType(RadarInfoOverlay).evaluate().isNotEmpty,
    );
    final site = find.text(wrapped('KTBW\nVCP 212 · Precip'));
    expect(site, findsOneWidget);
    expect(
      find.text(InfoBlock.breakOnlyAtSeparators('BR 0.5° · max 53 dBZ')),
      findsOneWidget,
    );
    final before = tester.getRect(site);

    await tester.dragFrom(
      tester.getCenter(find.byType(AnnotatedRadarViewport)),
      const Offset(120, -80),
    );
    await tester.pumpAndSettle();
    expect(tester.getRect(site), before);
  });
}

Future<void> _waitUntil(WidgetTester tester, bool Function() condition) async {
  for (var i = 0; i < 800; i++) {
    if (condition()) break;
    await tester.runAsync(
      () => Future<void>.delayed(const Duration(milliseconds: 25)),
    );
    await tester.pump();
  }
  expect(condition(), isTrue, reason: 'condition never became true');
}
