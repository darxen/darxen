import 'package:darxen/src/licenses.dart';
import 'package:darxen/widgets/about_page.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:package_info_plus/package_info_plus.dart';
import 'package:url_launcher_platform_interface/link.dart';
import 'package:url_launcher_platform_interface/url_launcher_platform_interface.dart';

/// Records the URLs opened; [opens] says whether a browser took them.
class FakeLauncher extends UrlLauncherPlatform {
  final launched = <(String, PreferredLaunchMode)>[];
  bool opens = true;

  @override
  LinkDelegate? get linkDelegate => null;

  @override
  Future<bool> supportsMode(PreferredLaunchMode mode) async => true;

  @override
  Future<bool> launchUrl(String url, LaunchOptions options) async {
    launched.add((url, options.mode));
    return opens;
  }
}

void main() {
  late FakeLauncher launcher;

  setUp(() {
    PackageInfo.setMockInitialValues(
      appName: 'Darxen',
      packageName: 'org.darxen.darxen',
      version: '0.1.0',
      buildNumber: '10',
      buildSignature: '',
    );
    launcher = FakeLauncher();
    UrlLauncherPlatform.instance = launcher;
  });

  Future<void> pumpAbout(WidgetTester tester) async {
    await tester.binding.setSurfaceSize(const Size(500, 1000));
    addTearDown(() => tester.binding.setSurfaceSize(null));
    await tester.pumpWidget(const MaterialApp(home: AboutPage()));
    await tester.pumpAndSettle();
  }

  test(
    'the version line: version, build, and the commit if built with one',
    () {
      final info = PackageInfo(
        appName: 'Darxen',
        packageName: 'org.darxen.darxen',
        version: '0.1.0',
        buildNumber: '10',
      );
      expect(versionLine(info, commit: ''), 'Version 0.1.0 (10)');
      expect(
        versionLine(info, commit: 'abc1234'),
        'Version 0.1.0 (10) · abc1234',
      );
    },
  );

  testWidgets('shows the version, the data notice and the links', (
    tester,
  ) async {
    await pumpAbout(tester);
    expect(find.text('Version 0.1.0 (10)'), findsOneWidget);
    expect(find.text(dataNotice), findsOneWidget);
    expect(find.text('Privacy policy'), findsOneWidget);
    expect(find.text('Website'), findsOneWidget);
    expect(find.text('Source code'), findsOneWidget);
    expect(find.text('Open-source licenses'), findsOneWidget);
  });

  testWidgets('a link opens in the browser', (tester) async {
    await pumpAbout(tester);
    await tester.tap(find.text('Privacy policy'));
    await tester.pump();
    expect(launcher.launched, [
      (privacyUrl, PreferredLaunchMode.externalApplication),
    ]);
    expect(find.byType(SnackBar), findsNothing);
  });

  testWidgets('without a browser, the address is shown to copy', (
    tester,
  ) async {
    launcher.opens = false;
    await pumpAbout(tester);
    await tester.tap(find.text('Source code'));
    await tester.pumpAndSettle();
    expect(find.byType(SnackBar), findsOneWidget);
    expect(
      find.descendant(
        of: find.byType(SnackBar),
        matching: find.text(sourceUrl),
      ),
      findsOneWidget,
    );
    expect(find.text('Copy'), findsOneWidget);
  });

  testWidgets('the licenses page opens', (tester) async {
    await pumpAbout(tester);
    await tester.tap(find.text('Open-source licenses'));
    await tester.pumpAndSettle();
    expect(find.byType(LicensePage), findsOneWidget);
  });

  test(
    'the license registry: Darxen, the font, the data and the crates',
    () async {
      final entries = await licenseEntries(rootBundle).toList();
      final packages = {for (final e in entries) ...e.packages};
      expect(
        packages,
        containsAll([
          'Darxen',
          'Noto Sans Mono',
          dataCreditsPackage,
          'ureq',
          'rustls',
          'webpki-roots',
        ]),
      );
      expect(
        packages,
        isNot(contains('darxen_core')),
        reason: 'our own crates',
      );
      String text(String package) => entries
          .where((e) => e.packages.contains(package))
          .expand((e) => e.paragraphs)
          .map((p) => p.text)
          .join('\n');
      expect(
        text('webpki-roots'),
        contains('Community Data License Agreement - Permissive'),
      );
      expect(text('Darxen'), contains('Apache License'));
      expect(text('Noto Sans Mono'), contains('SIL OPEN FONT LICENSE'));
      expect(text(dataCreditsPackage), contains('public domain'));
    },
  );

  test('registerLicenses adds them to the LicenseRegistry', () async {
    TestWidgetsFlutterBinding.ensureInitialized();
    registerLicenses();
    final packages = {
      await for (final e in LicenseRegistry.licenses) ...e.packages,
    };
    expect(packages, containsAll(['Darxen', 'webpki-roots']));
  });
}
