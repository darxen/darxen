import 'package:darxen/main.dart';
import 'package:darxen/src/rust/api/annotation.dart';
import 'package:darxen/src/rust/api/live.dart';
import 'package:darxen/src/rust/api/products.dart';
import 'package:darxen/src/rust/frb_generated.dart';
import 'package:darxen/widgets/product_toolbar.dart';
import 'package:darxen/widgets/radar_loop.dart';
import 'package:darxen/widgets/radar_info_overlay.dart';
import 'package:darxen/widgets/radar_view.dart';
import 'package:darxen/widgets/radar_viewport.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:material_ui/material_ui.dart';

import '../test/site_switch_test.dart' show FakeSources;

/// Every `mock://` path decodes to the mock sweep (KTBW, 0.5°).
List<LiveFrameInfo> _frames(String prefix) => [
  for (var i = 0; i < 2; i++) LiveFrameInfo(path: 'mock://$prefix$i', scanTimeEpoch: 1794931200 + 300 * i, seq: i),
];

Future<void> _waitUntil(WidgetTester tester, bool Function() condition) async {
  for (var i = 0; i < 400 && !condition(); i++) {
    await tester.runAsync(() => Future<void>.delayed(const Duration(milliseconds: 25)));
    await tester.pump();
  }
  expect(condition(), isTrue, reason: 'condition never became true');
}

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  setUpAll(() async => RustLib.init());

  testWidgets('a product switch keeps the site, map and view; the old picture stays until the new one', (
    tester,
  ) async {
    final fakes = FakeSources();
    final config = ValueNotifier(defaultAnnotationConfig().copyWith(time: TimeDisplay.utc));
    await tester.pumpWidget(
      MaterialApp(
        home: Align(
          alignment: Alignment.topLeft,
          child: SizedBox(
            width: 800,
            height: 600,
            child: RadarHome(source: 'live://KTBW/N0Q', config: config, open: fakes.open),
          ),
        ),
      ),
    );
    RadarPainter? painter() => tester
        .widgetList<CustomPaint>(find.byType(CustomPaint))
        .map((p) => p.painter)
        .whereType<RadarPainter>()
        .firstOrNull;
    await fakes.send(tester, 'live://KTBW/N0Q', _frames('q'));
    await _waitUntil(tester, () => painter() != null);
    expect(find.byType(ProductToolbar), findsOneWidget);
    expect(find.text('Tilt 0.5° ▾'), findsOneWidget, reason: 'the real angle, from the frame');

    final sweep = painter()!.sweep;
    final mapState = tester.state(find.byType(RadarView));
    final viewState = tester.state<RadarViewportState>(find.byType(RadarViewport));
    final view = painter()!.view!.value.clone();

    await tester.sendKeyEvent(LogicalKeyboardKey.digit2);
    await tester.pump();
    expect(fakes.opened.last.$1, 'live://KTBW/N0U');
    expect(find.text('Loading Velocity ~0.5°…'), findsOneWidget);
    expect(painter()!.sweep, same(sweep), reason: 'the old picture stays');
    final velocityChip = tester.widget<ProductChip>(find.byKey(ValueKey('chip-${Family.velocity.name}')));
    expect(velocityChip.selected, isTrue);

    await fakes.send(tester, 'live://KTBW/N0U', _frames('u'));
    await _waitUntil(tester, () => !identical(painter()?.sweep, sweep));
    expect(find.text('Loading Velocity ~0.5°…'), findsNothing);
    expect(tester.state(find.byType(RadarView)), same(mapState), reason: 'the map is kept, not reloaded');
    expect(tester.state(find.byType(RadarViewport)), same(viewState));
    expect(painter()!.view!.value, view, reason: 'same site: the view stays put');

    // ` goes back at once: the warm product's frames are still decoded.
    final loop = tester.state<RadarLoopViewState>(find.byType(RadarLoopView));
    expect(loop.sweeps.paths, containsAll(['mock://q0', 'mock://q1']), reason: 'the warm frames are kept');
    await tester.sendKeyEvent(LogicalKeyboardKey.backquote);
    await tester.pump();
    await tester.pump();
    expect(fakes.opened.length, 2, reason: 'no new watch');
    expect(painter()!.sweep, same(sweep), reason: 'the same decoded sweep: no reload');
    expect(loop.sweeps.paths, containsAll(['mock://u0', 'mock://u1']), reason: 'and velocity is warm now');
    await tester.pumpWidget(const SizedBox());
  });
}
