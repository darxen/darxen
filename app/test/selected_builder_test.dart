import 'package:darxen/widgets/selected_builder.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  testWidgets('rebuilds when the selected value changes, and only then', (
    tester,
  ) async {
    var builds = 0;
    Widget parity(ValueNotifier<int> n) => SelectedBuilder(
      listenable: n,
      select: () => n.value.isEven,
      builder: (context) {
        builds++;
        return Text(
          n.value.isEven ? 'even' : 'odd',
          textDirection: TextDirection.ltr,
        );
      },
    );
    final a = ValueNotifier(0), b = ValueNotifier(1);
    addTearDown(a.dispose);
    addTearDown(b.dispose);
    await tester.pumpWidget(parity(a));
    a.value = 2;
    await tester.pump();
    expect(builds, 1);
    a.value = 3;
    await tester.pump();
    expect(find.text('odd'), findsOneWidget);
    expect(builds, 2);

    // Another listenable: the old one no longer counts.
    await tester.pumpWidget(parity(b));
    expect(builds, 3);
    a.value = 4;
    await tester.pump();
    expect(builds, 3);
    b.value = 2;
    await tester.pump();
    expect(find.text('even'), findsOneWidget);
  });
}
