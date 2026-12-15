import 'dart:async';
import 'dart:math' as math;
import 'dart:ui' show AppExitType;

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';
import 'package:url_launcher/url_launcher.dart';

import '../widgets/loop_control_bar.dart' show kLoopBarHeight;
import 'app_prefs.dart';
import 'rust/api/update.dart' as rust;
import 'rust/api/update.dart' show UpdateState, UpdateStatus;

export 'rust/api/update.dart' show UpdateState, UpdateStatus;

/// The desktop updater (`api::update` in Rust); a fake in tests.
abstract interface class UpdateBridge {
  /// The status now: [UpdateState.unavailable] unless this is an installed
  /// desktop build.
  UpdateStatus status();

  /// Every status change, starting with the current one.
  Stream<UpdateStatus> watch();

  /// Checks the feed and downloads a newer version, in the background.
  void check();

  /// Quits and starts the downloaded version. Throws if it can't.
  Future<void> restart();
}

class RustUpdateBridge implements UpdateBridge {
  const RustUpdateBridge();

  @override
  UpdateStatus status() => rust.updateStatus();

  @override
  Stream<UpdateStatus> watch() => rust.watchUpdates();

  @override
  void check() => rust.checkForUpdates();

  @override
  Future<void> restart() async {
    await rust.restartToUpdate();
    // The updater is waiting for this process to end. Quit the way the
    // window's close button does, so the engine shuts down first.
    await ServicesBinding.instance.exitApplication(AppExitType.required);
  }
}

/// When the app checks for updates by itself.
class UpdatePolicy {
  const UpdatePolicy({
    required this.enabled,
    this.firstCheckDelay = const Duration(seconds: 60),
    this.interval = const Duration(hours: 12),
  });

  /// No updater at all: the stores and the browser update the app.
  static const none = UpdatePolicy(enabled: false);

  /// The first check a minute after start, clear of the first radar load,
  /// then every 12 hours. A failed check waits for the next one.
  static const desktop = UpdatePolicy(enabled: true);

  /// [desktop] for the Linux and Windows apps, [none] elsewhere.
  static UpdatePolicy forPlatform({
    bool web = kIsWeb,
    TargetPlatform? platform,
  }) {
    if (web) return none;
    return switch (platform ?? defaultTargetPlatform) {
      TargetPlatform.linux || TargetPlatform.windows => desktop,
      _ => none,
    };
  }

  final bool enabled;
  final Duration firstCheckDelay;
  final Duration interval;
}

/// The desktop app's updates: checks on [policy]'s schedule while
/// [automatic], follows the download, and says once per version that it is
/// ready ([notice]).
class UpdateController extends ChangeNotifier {
  UpdateController({
    required this.bridge,
    required this.prefs,
    this.policy = UpdatePolicy.desktop,
  });

  final UpdateBridge bridge;
  final AppPrefs prefs;
  final UpdatePolicy policy;

  UpdateStatus? _status;
  StreamSubscription<UpdateStatus>? _watch;
  Timer? _first;
  Timer? _every;
  bool _automatic = true;
  UpdateStatus? _notice;
  bool _disposed = false;

  /// The updater's status; `null` when this build has none.
  UpdateStatus? get status => _status;

  /// Whether this build updates itself (an installed desktop app).
  bool get available =>
      _status != null && _status!.state != UpdateState.unavailable;

  /// Scheduled checks are on (`v1.desktopUpdates`).
  bool get automatic => _automatic;

  /// A version to announce: ready, or out but only by download. Cleared by
  /// [noticeShown], and never the same version twice.
  UpdateStatus? get notice => _notice;

  /// Whether "Check now" can start a check.
  bool get canCheck => switch (_status?.state) {
    UpdateState.idle ||
    UpdateState.failed ||
    UpdateState.manualDownload => true,
    _ => false,
  };

  /// Reads the setting and the updater's status, then schedules the checks.
  /// Does nothing under [UpdatePolicy.none] or in a build without updates.
  Future<void> start() async {
    if (!policy.enabled) return;
    await prefs.load();
    if (_disposed) return;
    _automatic = prefs.desktopUpdates;
    final status = bridge.status();
    if (status.state == UpdateState.unavailable) return;
    _apply(status);
    _watch = bridge.watch().listen(_apply);
    _schedule();
  }

  void _apply(UpdateStatus status) {
    if (_disposed) return;
    _status = status;
    final announce =
        status.state == UpdateState.ready ||
        status.state == UpdateState.manualDownload;
    if (announce &&
        status.version != prefs.updateNoticeShown &&
        _notice?.version != status.version) {
      _notice = status;
    }
    notifyListeners();
  }

  void _schedule() {
    _first?.cancel();
    _every?.cancel();
    _every = null;
    if (!_automatic) return;
    _first = Timer(policy.firstCheckDelay, () {
      bridge.check();
      _every = Timer.periodic(policy.interval, (_) => bridge.check());
    });
  }

  /// Turns scheduled checks on or off; [checkNow] works either way.
  Future<void> setAutomatic(bool on) async {
    if (on == _automatic) return;
    _automatic = on;
    notifyListeners();
    if (available) _schedule();
    await prefs.setDesktopUpdates(on);
  }

  /// Checks now, if nothing is running and no update is ready.
  void checkNow() {
    if (canCheck) bridge.check();
  }

  /// Quits and starts the downloaded version. Returns why not, if it can't.
  Future<String?> restartNow() async {
    try {
      await bridge.restart();
      return null;
    } catch (e) {
      return '$e';
    }
  }

  /// [notice] was shown: not again for its version.
  Future<void> noticeShown() async {
    final version = _notice?.version;
    _notice = null;
    if (version != null) await prefs.setUpdateNoticeShown(version);
  }

  @override
  void dispose() {
    _disposed = true;
    _first?.cancel();
    _every?.cancel();
    _watch?.cancel();
    super.dispose();
  }
}

/// Hands the [UpdateController] to the pages below it (About).
class UpdateScope extends InheritedNotifier<UpdateController> {
  const UpdateScope({
    super.key,
    required UpdateController controller,
    required super.child,
  }) : super(notifier: controller);

  static UpdateController? maybeOf(BuildContext context) =>
      context.dependOnInheritedWidgetOfExactType<UpdateScope>()?.notifier;
}

/// "Darxen 0.1.2 is ready. It starts next time you open Darxen."
String noticeText(UpdateStatus status) => status.state == UpdateState.ready
    ? 'Darxen ${status.version} is ready. It starts next time you open '
          'Darxen.'
    : 'Darxen ${status.version} is out. This copy can\'t update itself: '
          'download the new one.';

/// Shows [UpdateController.notice] as one SnackBar, with "Restart now" (or
/// "Download"). Sits below the app's ScaffoldMessenger
/// (`MaterialApp.builder`).
class UpdateNotices extends StatefulWidget {
  const UpdateNotices({
    super.key,
    required this.controller,
    required this.child,
  });

  final UpdateController controller;
  final Widget child;

  @override
  State<UpdateNotices> createState() => _UpdateNoticesState();
}

class _UpdateNoticesState extends State<UpdateNotices> {
  @override
  void initState() {
    super.initState();
    widget.controller.addListener(_changed);
    // A notice set before this was listening.
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) _changed();
    });
  }

  @override
  void dispose() {
    widget.controller.removeListener(_changed);
    super.dispose();
  }

  void _changed() {
    final notice = widget.controller.notice;
    if (notice == null) return;
    unawaited(widget.controller.noticeShown());
    final messenger = ScaffoldMessenger.maybeOf(context);
    if (messenger == null) return;
    final ready = notice.state == UpdateState.ready;
    // Floats above the loop bar, at most 560 wide, so the map and the loop
    // controls stay usable while it's up.
    final width = MediaQuery.sizeOf(context).width;
    final side = math.max(8.0, (width - 560) / 2);
    messenger.showSnackBar(
      SnackBar(
        key: const Key('updateNotice'),
        content: Text(noticeText(notice)),
        behavior: SnackBarBehavior.floating,
        margin: EdgeInsets.fromLTRB(side, 0, side, kLoopBarHeight + 8),
        showCloseIcon: true,
        duration: const Duration(seconds: 10),
        // Gone after 10 s even with its action: About keeps "Restart now".
        persist: false,
        action: SnackBarAction(
          label: ready ? 'Restart now' : 'Download',
          onPressed: () => ready
              ? restartWithMessage(context, widget.controller)
              : openUpdateUrl(context, notice.url),
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) => widget.child;
}

/// [UpdateController.restartNow], with any failure in a SnackBar.
Future<void> restartWithMessage(
  BuildContext context,
  UpdateController controller,
) async {
  final error = await controller.restartNow();
  if (error == null || !context.mounted) return;
  ScaffoldMessenger.maybeOf(context)
      ?.showSnackBar(SnackBar(content: Text('Couldn\'t restart: $error')));
}

/// Opens a release page, or shows its address to copy.
Future<void> openUpdateUrl(BuildContext context, String url) async {
  var opened = false;
  try {
    opened = await launchUrl(
      Uri.parse(url),
      mode: LaunchMode.externalApplication,
    );
  } on PlatformException {
    opened = false;
  }
  if (opened || !context.mounted) return;
  ScaffoldMessenger.maybeOf(context)?.showSnackBar(
    SnackBar(
      content: SelectableText(url),
      action: SnackBarAction(
        label: 'Copy',
        onPressed: () => Clipboard.setData(ClipboardData(text: url)),
      ),
    ),
  );
}
