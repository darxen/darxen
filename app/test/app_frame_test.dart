import 'package:darxen/main.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

void main() {
  testWidgets(
    'the app frame keeps its content clear of the system bars, with light icons',
    (tester) async {
      const bars = EdgeInsets.only(top: 40, bottom: 48);
      await tester.pumpWidget(
        MaterialApp(
          home: MediaQuery(
            data: const MediaQueryData(
              size: Size(800, 600),
              padding: bars,
              viewPadding: bars,
            ),
            child: AppFrame(child: Container(key: const Key('content'))),
          ),
        ),
      );
      final rect = tester.getRect(find.byKey(const Key('content')));
      expect(rect.top, 40, reason: 'below the status bar');
      expect(rect.bottom, 600 - 48, reason: 'above the navigation bar');
      final style = tester.widget<AnnotatedRegion<SystemUiOverlayStyle>>(
        find.byType(AnnotatedRegion<SystemUiOverlayStyle>).first,
      );
      expect(style.value.statusBarIconBrightness, Brightness.light);
      expect(style.value.systemNavigationBarIconBrightness, Brightness.light);
    },
  );
}
