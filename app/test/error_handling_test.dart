import 'package:darxen/src/error_handling.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart' show MaterialApp;

class _Throws extends StatelessWidget {
  const _Throws();

  @override
  Widget build(BuildContext context) =>
      throw StateError('A LiveRadarController was used after being disposed');
}

void main() {
  late List<String> logged;

  /// [installErrorHandling], undone before the test ends (the test
  /// framework checks its own handler is back).
  void install(WidgetTester tester) {
    final onError = FlutterError.onError;
    final platformOnError = PlatformDispatcher.instance.onError;
    final builder = ErrorWidget.builder;
    logged = [];
    installErrorHandling(log: logged.add);
    addTearDown(() {
      FlutterError.onError = onError;
      PlatformDispatcher.instance.onError = platformOnError;
      ErrorWidget.builder = builder;
    });
  }

  testWidgets('a widget that throws: logged, and shown with a Copy button', (
    tester,
  ) async {
    install(tester);
    String? copied;
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
      SystemChannels.platform,
      (call) async {
        if (call.method == 'Clipboard.setData')
          copied = (call.arguments as Map)['text'] as String;
        return null;
      },
    );
    addTearDown(
      () => tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
        SystemChannels.platform,
        null,
      ),
    );

    await tester.pumpWidget(const Center(child: _Throws()));
    expect(logged, hasLength(1));
    expect(logged.single, startsWith('Darxen error:'));
    expect(logged.single, contains('used after being disposed'));

    expect(find.byType(CopyableErrorWidget), findsOneWidget);
    expect(find.textContaining('used after being disposed'), findsOneWidget);
    await tester.tap(find.byKey(const Key('copyError')));
    expect(
      copied,
      startsWith(
        'Bad state: A LiveRadarController was used after being disposed',
      ),
    );
    expect(copied, contains('_Throws.build'), reason: 'with the stack');

    // The same error again (a rebuild while still broken): one line.
    await tester.pumpWidget(const Center(child: SizedBox(child: _Throws())));
    expect(logged, hasLength(2));
    expect(logged.last, startsWith('Darxen error (again):'));
  });

  testWidgets('uncaught async errors are logged and handled', (tester) async {
    install(tester);
    final handled = PlatformDispatcher.instance.onError!(
      StateError('late'),
      StackTrace.current,
    );
    expect(handled, isTrue);
    expect(logged.single, startsWith('Darxen uncaught error: Bad state: late'));
  });

  testWidgets('selectable in the app (an Overlay above)', (tester) async {
    install(tester);
    await tester.pumpWidget(const MaterialApp(home: Center(child: _Throws())));
    expect(find.byType(CopyableErrorWidget), findsOneWidget);
    expect(find.byType(SelectableRegion), findsOneWidget);
  });

  testWidgets('plain text outside an app (no localizations above)', (
    tester,
  ) async {
    install(tester);
    await tester.pumpWidget(
      MediaQuery(
        data: const MediaQueryData(),
        child: Directionality(
          textDirection: TextDirection.ltr,
          child: Overlay(
            initialEntries: [
              OverlayEntry(builder: (_) => const Center(child: _Throws())),
            ],
          ),
        ),
      ),
    );
    expect(find.byType(CopyableErrorWidget), findsOneWidget);
    expect(find.byType(SelectableRegion), findsNothing);
    expect(logged, hasLength(1), reason: 'the error widget itself built');
  });
}
