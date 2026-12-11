import 'dart:async';

import 'package:darxen/src/rust/api/annotation.dart';
import 'package:darxen/src/rust/api/live.dart';
import 'package:darxen/widgets/frame_errors.dart';
import 'package:darxen/widgets/live_radar.dart';
import 'package:darxen/widgets/radar_info_overlay.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:package_info_plus/package_info_plus.dart';

String? message(
  LiveErrorKind? kind, {
  bool offline = false,
  bool frames = false,
}) => frameErrorMessage(
  kind: kind,
  offline: offline,
  hasFrames: frames,
  name: 'KTBW Reflectivity 0.5°',
);

const reach = "Couldn't reach the radar server.";

LiveUpdate update({
  bool frames = false,
  bool offline = false,
  String? error,
  LiveErrorKind? errorKind,
}) => LiveUpdate(
  noFrames: false,
  site: 'KTBW',
  product: 'N0Q',
  frames: [
    if (frames)
      LiveFrameInfo(
        path: '/cache/f0.sn',
        scanTimeEpoch: 0,
        seq: 0,
        cut: FrameCut.unknown,
        sailsIndex: 0,
      ),
  ],
  newFrames: 0,
  listedAtEpoch: 1794931200,
  nextCheckEpoch: 0,
  transport: 'FTP',
  transportFallback: true,
  offline: offline,
  error: error,
  errorKind: errorKind,
);

void main() {
  group('frameErrorMessage', () {
    test('an unreachable server, with and without scans', () {
      expect(
        message(LiveErrorKind.unreachable),
        '$reach Check your connection.',
      );
      expect(
        message(LiveErrorKind.unreachable, frames: true),
        '$reach Showing saved scans.',
      );
      // Offline says the same, whatever else failed.
      expect(message(null, offline: true), '$reach Check your connection.');
      expect(
        message(LiveErrorKind.missing, offline: true, frames: true),
        '$reach Showing saved scans.',
      );
    });

    test('routine failures say nothing while scans load', () {
      expect(message(LiveErrorKind.missing, frames: true), isNull);
      expect(message(LiveErrorKind.badData, frames: true), isNull);
      expect(message(LiveErrorKind.noFrames, frames: true), isNull);
    });

    test('each kind without scans', () {
      expect(
        message(LiveErrorKind.badData),
        "This radar's data couldn't be read.",
      );
      expect(
        message(LiveErrorKind.storage),
        "Couldn't save radar data on this device.",
      );
      expect(
        message(LiveErrorKind.storage, frames: true),
        "Couldn't save radar data on this device.",
      );
      expect(message(LiveErrorKind.noFrames), 'No recent scans');
      expect(
        message(LiveErrorKind.missing),
        "Couldn't load KTBW Reflectivity 0.5°.",
      );
      expect(
        message(LiveErrorKind.invalid),
        "Couldn't load KTBW Reflectivity 0.5°.",
      );
      expect(message(null), "Couldn't load KTBW Reflectivity 0.5°.");
    });
  });

  test(
    'the report has the chain, the source, the transport and the version',
    () {
      final report = frameErrorReport(
        const FrameError(
          message: "$reach Check your connection.",
          detail: 'LIST: timed out; GET sn.0001: HTTP 503',
          kind: LiveErrorKind.unreachable,
          uri: 'live://KTBW/N0Q',
          transport: 'FTP',
          transportFallback: true,
          listedAtEpoch: 1794931200,
        ),
        version: 'Version 0.1.0 (10) · abc123',
      );
      expect(
        report,
        "$reach Check your connection.\n"
        '\n'
        'Error:\n'
        '  LIST: timed out\n'
        '  GET sn.0001: HTTP 503\n'
        'Kind: unreachable\n'
        'Source: live://KTBW/N0Q\n'
        'Transport: FTP (HTTPS unavailable)\n'
        'Last listed: 2026-11-17 16:00:00Z\n'
        'App: Version 0.1.0 (10) · abc123',
      );
      final first = frameErrorReport(
        const FrameError(message: 'm', detail: 'd'),
        version: 'v',
      );
      expect(
        first,
        contains('Transport: none yet (not listed since the source opened)'),
      );
      expect(first, contains('Last listed: never'));
    },
  );

  group('the line', () {
    late StreamController<LiveUpdate> updates;
    late LiveRadarController controller;
    String? copied;

    setUp(() {
      updates = StreamController<LiveUpdate>();
      controller = LiveRadarController(
        updates.stream,
        label: 'KTBW N0Q',
        uri: 'live://KTBW/N0Q',
      );
      PackageInfo.setMockInitialValues(
        appName: 'Darxen',
        packageName: 'org.darxen.darxen',
        version: '0.1.0',
        buildNumber: '10',
        buildSignature: '',
      );
      copied = null;
    });

    tearDown(() {
      controller.dispose();
      updates.close();
    });

    Future<void> show(WidgetTester tester, {bool details = true}) async {
      tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
        SystemChannels.platform,
        (call) async {
          if (call.method == 'Clipboard.setData') {
            copied = (call.arguments as Map)['text'] as String;
          }
          return null;
        },
      );
      await tester.pumpWidget(
        MaterialApp(
          home: FrameErrorDetailsScope(
            enabled: details,
            child: Scaffold(
              body: Center(child: NextUpdateLine(controller: controller)),
            ),
          ),
        ),
      );
      updates.add(
        update(
          offline: true,
          error: 'LIST: connection refused',
          errorKind: LiveErrorKind.unreachable,
        ),
      );
      await tester.pump();
      await tester.pump();
    }

    testWidgets('opens its details, and Copy copies the report', (
      tester,
    ) async {
      await show(tester);
      final line = find.byKey(const Key('frameError'));
      expect(line, findsOneWidget);
      expect(
        find.text("$reach Check your connection.  Details"),
        findsOneWidget,
      );
      expect(tester.getSize(line).height, greaterThanOrEqualTo(48));
      expect(
        tester.getSemantics(line),
        matchesSemantics(
          isButton: true,
          hasTapAction: true,
          label: "$reach Check your connection.  Details",
        ),
      );

      await tester.tap(line);
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('frameErrorDetails')), findsOneWidget);
      final report = tester
          .widget<SelectableText>(find.byKey(const Key('frameErrorReport')))
          .data!;
      expect(report, contains('  LIST: connection refused'));
      expect(report, contains('Source: live://KTBW/N0Q'));
      expect(report, contains('Transport: FTP (HTTPS unavailable)'));
      expect(report, contains('App: Version 0.1.0 (10)'));

      await tester.tap(find.byKey(const Key('copyFrameError')));
      await tester.pump();
      expect(copied, report);
      expect(find.text('Copied'), findsOneWidget);
    });

    testWidgets('a narrow window gets a sheet, a wide one a dialog', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(400, 800);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await show(tester);
      await tester.tap(find.byKey(const Key('frameError')));
      await tester.pumpAndSettle();
      expect(find.byType(BottomSheet), findsOneWidget);
      expect(find.byType(Dialog), findsNothing);
      // Back closes it.
      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('frameErrorDetails')), findsNothing);

      tester.view.physicalSize = const Size(1200, 800);
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('frameError')));
      await tester.pumpAndSettle();
      expect(find.byType(Dialog), findsOneWidget);
    });

    testWidgets('the car shows the message alone', (tester) async {
      await show(tester, details: false);
      expect(find.text("$reach Check your connection."), findsOneWidget);
      expect(find.byKey(const Key('frameError')), findsNothing);
    });
  });
}
