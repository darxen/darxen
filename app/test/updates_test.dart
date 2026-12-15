import 'dart:async';

import 'package:darxen/src/app_prefs.dart';
import 'package:darxen/src/updates.dart';
import 'package:darxen/widgets/about_page.dart';
import 'package:darxen/widgets/loop_control_bar.dart' show kLoopBarHeight;
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:package_info_plus/package_info_plus.dart';
import 'package:url_launcher_platform_interface/link.dart';
import 'package:url_launcher_platform_interface/url_launcher_platform_interface.dart';

UpdateStatus st(
  UpdateState state, {
  String version = '',
  int percent = 0,
  String notes = '',
  String url = '',
  String message = '',
  int? checkedAt,
}) => UpdateStatus(
  state: state,
  current: '0.1.1',
  version: version,
  percent: percent,
  notes: notes,
  url: url,
  message: message,
  checkedAtEpoch: checkedAt,
);

/// The updater, driven by the test: [push] is what Rust would stream.
class FakeBridge implements UpdateBridge {
  FakeBridge([UpdateStatus? initial])
    : current = initial ?? st(UpdateState.idle);

  UpdateStatus current;
  int checks = 0;
  int restarts = 0;
  Object? restartError;
  final _stream = StreamController<UpdateStatus>.broadcast(sync: true);

  void push(UpdateStatus s) {
    current = s;
    _stream.add(s);
  }

  @override
  UpdateStatus status() => current;

  @override
  Stream<UpdateStatus> watch() => _stream.stream;

  @override
  void check() => checks++;

  @override
  Future<void> restart() async {
    restarts++;
    if (restartError != null) throw restartError!;
  }
}

class FakeLauncher extends UrlLauncherPlatform {
  final launched = <String>[];

  @override
  LinkDelegate? get linkDelegate => null;

  @override
  Future<bool> supportsMode(PreferredLaunchMode mode) async => true;

  @override
  Future<bool> launchUrl(String url, LaunchOptions options) async {
    launched.add(url);
    return true;
  }
}

void main() {
  late FakeBridge bridge;
  late MemoryStore store;

  setUp(() {
    bridge = FakeBridge();
    store = MemoryStore();
    PackageInfo.setMockInitialValues(
      appName: 'Darxen',
      packageName: 'org.darxen.darxen',
      version: '0.1.1',
      buildNumber: '3',
      buildSignature: '',
    );
  });

  UpdateController controller([UpdatePolicy policy = UpdatePolicy.desktop]) =>
      UpdateController(bridge: bridge, prefs: AppPrefs(store), policy: policy);

  group('UpdatePolicy', () {
    test('desktop on Linux and Windows, none elsewhere', () {
      UpdatePolicy p(TargetPlatform t, {bool web = false}) =>
          UpdatePolicy.forPlatform(web: web, platform: t);
      expect(p(TargetPlatform.linux).enabled, isTrue);
      expect(p(TargetPlatform.windows).enabled, isTrue);
      expect(p(TargetPlatform.android).enabled, isFalse);
      expect(p(TargetPlatform.macOS).enabled, isFalse);
      expect(p(TargetPlatform.linux, web: true).enabled, isFalse);
    });
  });

  group('UpdateController', () {
    testWidgets('first checks a minute after start, then every 12 hours', (
      tester,
    ) async {
      final c = controller();
      addTearDown(c.dispose);
      await c.start();
      await tester.pump(const Duration(seconds: 59));
      expect(bridge.checks, 0);
      await tester.pump(const Duration(seconds: 1));
      expect(bridge.checks, 1);
      await tester.pump(const Duration(hours: 11, minutes: 59));
      expect(bridge.checks, 1);
      await tester.pump(const Duration(minutes: 1));
      expect(bridge.checks, 2);
      // A failure doesn't retry before the next scheduled check.
      bridge.push(st(UpdateState.failed, message: 'offline'));
      await tester.pump(const Duration(hours: 1));
      expect(bridge.checks, 2);
    });

    testWidgets('UpdatePolicy.none never asks the updater', (tester) async {
      bridge = FakeBridge(st(UpdateState.ready, version: '0.1.2'));
      final c = controller(UpdatePolicy.none);
      addTearDown(c.dispose);
      await c.start();
      await tester.pump(const Duration(days: 2));
      expect(bridge.checks, 0);
      expect(c.available, isFalse);
      expect(c.status, isNull);
    });

    testWidgets('an unavailable updater schedules nothing', (tester) async {
      bridge = FakeBridge(st(UpdateState.unavailable));
      final c = controller();
      addTearDown(c.dispose);
      await c.start();
      await tester.pump(const Duration(days: 2));
      expect(bridge.checks, 0);
      expect(c.available, isFalse);
    });

    testWidgets('with automatic checks off, Check now still works', (
      tester,
    ) async {
      store.values['v1.desktopUpdates'] = 'false';
      final c = controller();
      addTearDown(c.dispose);
      await c.start();
      expect(c.automatic, isFalse);
      await tester.pump(const Duration(days: 1));
      expect(bridge.checks, 0);
      c.checkNow();
      expect(bridge.checks, 1);
      // On again: saved, and scheduled.
      await c.setAutomatic(true);
      expect(store.values['v1.desktopUpdates'], 'true');
      await tester.pump(const Duration(minutes: 1));
      expect(bridge.checks, 2);
    });

    testWidgets('Check now waits while busy or ready', (tester) async {
      final c = controller();
      addTearDown(c.dispose);
      await c.start();
      for (final busy in [
        UpdateState.checking,
        UpdateState.downloading,
        UpdateState.ready,
      ]) {
        bridge.push(st(busy, version: '0.1.2'));
        await tester.pump();
        c.checkNow();
      }
      expect(bridge.checks, 0);
    });

    testWidgets('announces each version once, even across runs', (
      tester,
    ) async {
      final c = controller();
      addTearDown(c.dispose);
      await c.start();
      bridge.push(st(UpdateState.downloading, version: '0.1.2'));
      await tester.pump();
      expect(c.notice, isNull);
      bridge.push(st(UpdateState.ready, version: '0.1.2'));
      await tester.pump();
      expect(c.notice?.version, '0.1.2');
      await c.noticeShown();
      expect(c.notice, isNull);
      bridge.push(st(UpdateState.ready, version: '0.1.2'));
      await tester.pump();
      expect(c.notice, isNull);
      expect(store.values['v1.updateNoticeShown'], '0.1.2');

      // Next run, 0.1.2 still pending: no second notice.
      bridge = FakeBridge(st(UpdateState.ready, version: '0.1.2'));
      final next = controller();
      addTearDown(next.dispose);
      await next.start();
      expect(next.notice, isNull);
      bridge.push(st(UpdateState.ready, version: '0.1.3'));
      await tester.pump();
      expect(next.notice?.version, '0.1.3');
    });
  });

  group('the ready SnackBar', () {
    Future<UpdateController> pumpApp(WidgetTester tester) async {
      final c = controller();
      addTearDown(c.dispose);
      await tester.pumpWidget(
        UpdateScope(
          controller: c,
          child: MaterialApp(
            builder: (context, child) =>
                UpdateNotices(controller: c, child: child!),
            home: const Scaffold(body: SizedBox()),
          ),
        ),
      );
      await c.start();
      return c;
    }

    testWidgets('shows once per version, with Restart now', (tester) async {
      await pumpApp(tester);
      bridge.push(st(UpdateState.ready, version: '0.1.2'));
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 500));
      expect(
        find.text(
          'Darxen 0.1.2 is ready. It starts next time you open Darxen.',
        ),
        findsOneWidget,
      );
      await tester.tap(find.text('Restart now'));
      await tester.pump();
      expect(bridge.restarts, 1);
      await tester.pumpAndSettle(const Duration(seconds: 11));
      bridge.push(st(UpdateState.ready, version: '0.1.2'));
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 500));
      expect(find.byKey(const Key('updateNotice')), findsNothing);
    });

    testWidgets('goes away by itself after 10 s, despite its action', (
      tester,
    ) async {
      await pumpApp(tester);
      bridge.push(st(UpdateState.ready, version: '0.1.2'));
      await tester.pump();
      await tester.pump(const Duration(seconds: 1));
      expect(find.byKey(const Key('updateNotice')), findsOneWidget);
      await tester.pump(const Duration(seconds: 10));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('updateNotice')), findsNothing);
    });

    testWidgets('closes with its close button, clear of the loop bar', (
      tester,
    ) async {
      await pumpApp(tester);
      bridge.push(st(UpdateState.ready, version: '0.1.2'));
      await tester.pump();
      await tester.pump(const Duration(seconds: 1));
      final notice = find.byKey(const Key('updateNotice'));
      final screen = tester.getSize(find.byType(MaterialApp));
      final box = tester.getRect(
        find.descendant(of: notice, matching: find.byType(Material)).first,
      );
      expect(box.bottom, lessThanOrEqualTo(screen.height - kLoopBarHeight));
      await tester.tap(find.byIcon(Icons.close));
      await tester.pumpAndSettle();
      expect(notice, findsNothing);
      expect(bridge.restarts, 0);
    });

    testWidgets('a manual download offers the release page', (tester) async {
      final launcher = FakeLauncher();
      UrlLauncherPlatform.instance = launcher;
      await pumpApp(tester);
      const url = 'https://github.com/darxen/darxen/releases/tag/v0.1.2';
      bridge.push(st(UpdateState.manualDownload, version: '0.1.2', url: url));
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 500));
      expect(find.textContaining('Darxen 0.1.2 is out.'), findsOneWidget);
      await tester.tap(find.text('Download'));
      await tester.pump();
      expect(launcher.launched, [url]);
    });
  });

  group('About, Updates', () {
    Future<UpdateController> pumpAbout(
      WidgetTester tester,
      UpdateStatus initial,
    ) async {
      bridge = FakeBridge(initial);
      final c = controller();
      addTearDown(c.dispose);
      await c.start();
      await tester.binding.setSurfaceSize(const Size(500, 1400));
      addTearDown(() => tester.binding.setSurfaceSize(null));
      await tester.pumpWidget(
        UpdateScope(
          controller: c,
          child: const MaterialApp(home: AboutPage()),
        ),
      );
      await tester.pumpAndSettle();
      return c;
    }

    String stateText(WidgetTester tester) =>
        tester.widget<Text>(find.byKey(const Key('updateState'))).data!;

    bool enabled(WidgetTester tester, String key) =>
        tester.widget<TextButton>(find.byKey(Key(key))).onPressed != null;

    testWidgets('hidden without an updater', (tester) async {
      await pumpAbout(tester, st(UpdateState.unavailable));
      expect(find.byKey(const Key('aboutUpdates')), findsNothing);
      // And without a scope at all (the phone app).
      await tester.pumpWidget(const MaterialApp(home: AboutPage()));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('aboutUpdates')), findsNothing);
    });

    testWidgets('up to date, with the check time', (tester) async {
      final checked = DateTime.now().copyWith(hour: 14, minute: 14);
      await pumpAbout(
        tester,
        st(UpdateState.idle, checkedAt: checked.millisecondsSinceEpoch ~/ 1000),
      );
      expect(find.text('Installed: 0.1.1'), findsOneWidget);
      expect(stateText(tester), 'Up to date (checked 2:14 PM)');
      expect(enabled(tester, 'updateCheckNow'), isTrue);
      expect(find.byKey(const Key('updateRestart')), findsNothing);
      await tester.tap(find.byKey(const Key('updateCheckNow')));
      expect(bridge.checks, 1);
    });

    testWidgets('downloading, then ready with notes and Restart now', (
      tester,
    ) async {
      await pumpAbout(tester, st(UpdateState.idle));
      expect(stateText(tester), 'Not checked yet');
      bridge.push(st(UpdateState.downloading, version: '0.1.2', percent: 40));
      await tester.pump();
      expect(stateText(tester), 'Downloading 0.1.2… 40%');
      expect(enabled(tester, 'updateCheckNow'), isFalse);
      bridge.push(
        st(UpdateState.ready, version: '0.1.2', notes: 'Faster loops.'),
      );
      await tester.pump();
      expect(stateText(tester), '0.1.2 is ready: it starts next time');
      expect(find.byKey(const Key('updateCheckNow')), findsNothing);
      expect(find.text('Faster loops.'), findsOneWidget);
      await tester.tap(find.byKey(const Key('updateRestart')));
      await tester.pump();
      expect(bridge.restarts, 1);
    });

    testWidgets('a failed restart says why', (tester) async {
      await pumpAbout(tester, st(UpdateState.ready, version: '0.1.2'));
      bridge.restartError = 'No update is ready';
      await tester.tap(find.byKey(const Key('updateRestart')));
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 500));
      expect(
        find.text('Couldn\'t restart: No update is ready'),
        findsOneWidget,
      );
    });

    testWidgets('a manual download links to the release page', (tester) async {
      final launcher = FakeLauncher();
      UrlLauncherPlatform.instance = launcher;
      const url = 'https://github.com/darxen/darxen/releases/tag/v0.1.2';
      await pumpAbout(
        tester,
        st(UpdateState.manualDownload, version: '0.1.2', url: url),
      );
      expect(stateText(tester), startsWith('0.1.2 is out.'));
      await tester.tap(find.byKey(const Key('updateDownload')));
      await tester.pump();
      expect(launcher.launched, [url]);
    });

    testWidgets('a failure shows its message', (tester) async {
      await pumpAbout(
        tester,
        st(UpdateState.failed, message: 'Couldn\'t reach GitHub'),
      );
      expect(stateText(tester), 'Couldn\'t reach GitHub');
      expect(enabled(tester, 'updateCheckNow'), isTrue);
    });

    testWidgets('the switch turns automatic checks off and saves it', (
      tester,
    ) async {
      final c = await pumpAbout(tester, st(UpdateState.idle));
      await tester.tap(find.byKey(const Key('updateAutomatic')));
      await tester.pump();
      expect(c.automatic, isFalse);
      expect(store.values['v1.desktopUpdates'], 'false');
      await tester.pump(const Duration(days: 1));
      expect(bridge.checks, 0);
    });
  });

  testWidgets('check times: the time today, the date and time before', (
    tester,
  ) async {
    late BuildContext context;
    await tester.pumpWidget(
      MaterialApp(
        home: Builder(
          builder: (c) {
            context = c;
            return const SizedBox();
          },
        ),
      ),
    );
    final at = DateTime(2026, 12, 14, 14, 14);
    expect(checkTime(context, at, now: DateTime(2026, 12, 14, 20)), '2:14 PM');
    expect(
      checkTime(context, at, now: DateTime(2026, 12, 15, 8)),
      'Dec 14, 2:14 PM',
    );
  });
}
