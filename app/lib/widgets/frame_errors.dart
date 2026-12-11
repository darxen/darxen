import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';
import 'package:package_info_plus/package_info_plus.dart';

import '../src/rust/api/live.dart';
import 'about_page.dart' show versionLine;
import 'live_radar.dart';
import 'radar_info_overlay.dart' show InfoBox, infoTextStyle, kInfoErrorColor;

/// Phone sheets give way to a dialog from this width.
const kFrameErrorDialogMinWidth = 600.0;

/// The short message for a failed load, in plain words, or `null` when
/// the failure is routine and the loop goes on (a scan gone from the
/// server's ring, or one bad scan among good ones).
///
/// [kind] is `null` for a failure the fetcher didn't sort (the stream
/// itself failed); [offline] says the server could not be listed;
/// [hasFrames] that scans are on screen anyway; [name] names the source in
/// the catch-all: `KTBW Reflectivity 0.5°`.
String? frameErrorMessage({
  required LiveErrorKind? kind,
  required bool offline,
  required bool hasFrames,
  required String name,
}) {
  if (offline || kind == LiveErrorKind.unreachable) {
    return hasFrames
        ? "Couldn't reach the radar server. Showing saved scans."
        : "Couldn't reach the radar server. Check your connection.";
  }
  return switch (kind) {
    LiveErrorKind.storage => "Couldn't save radar data on this device.",
    LiveErrorKind.missing || LiveErrorKind.badData when hasFrames => null,
    LiveErrorKind.noFrames when hasFrames => null,
    LiveErrorKind.badData => "This radar's data couldn't be read.",
    LiveErrorKind.noFrames => 'No recent scans',
    _ => "Couldn't load $name.",
  };
}

/// A failed load: the [message] to show, and what goes in its details.
@immutable
class FrameError {
  const FrameError({
    required this.message,
    required this.detail,
    this.kind,
    this.uri,
    this.transport = '',
    this.transportFallback = false,
    this.listedAtEpoch,
  });

  /// From [source]'s stream error or its latest update's errors, or `null`
  /// when nothing failed or [frameErrorMessage] says it's routine. [name]
  /// overrides the source's own (`KTBW N0Q`) in the message.
  static FrameError? ofLive(LiveRadarController source, {String? name}) {
    final update = source.lastUpdate;
    final streamError = source.streamError;
    final offline = streamError == null && (update?.offline ?? false);
    final detail =
        streamError ??
        update?.error ??
        (offline ? 'the server could not be reached' : null);
    if (detail == null) return null;
    final kind = streamError == null ? update?.errorKind : null;
    final message = frameErrorMessage(
      kind: kind,
      offline: offline,
      hasFrames: source.frames.isNotEmpty,
      name:
          name ??
          (update == null ? source.label : '${update.site} ${update.product}'),
    );
    if (message == null) return null;
    return FrameError(
      message: message,
      detail: '$detail',
      kind: kind,
      uri: source.uri,
      transport: update?.transport ?? '',
      transportFallback: update?.transportFallback ?? false,
      listedAtEpoch: update?.listedAtEpoch?.toInt(),
    );
  }

  /// A short message in plain words (see [frameErrorMessage]).
  final String message;

  /// The technical text: the error chain, `; `-joined.
  final String detail;
  final LiveErrorKind? kind;

  /// The source that failed: `live://KTBW/N0Q`, or a file's path.
  final String? uri;

  /// `HTTPS`, `FTP`, or empty before the first listing.
  final String transport;

  /// Listed by FTP because HTTPS is unavailable.
  final bool transportFallback;

  /// When the server was last listed, Unix seconds.
  final int? listedAtEpoch;
}

/// The details behind [error], to read and copy: the message, the error
/// chain one per line, the source, how it was fetched and when last
/// listed, and the app [version] (`versionLine`).
String frameErrorReport(FrameError error, {required String version}) {
  final listed = error.listedAtEpoch;
  final transport = error.transport.isEmpty
      ? 'none yet (not listed since the source opened)'
      : error.transportFallback
      ? '${error.transport} (HTTPS unavailable)'
      : error.transport;
  return [
    error.message,
    '',
    'Error:',
    for (final part in error.detail.split('; ')) '  $part',
    if (error.kind != null) 'Kind: ${error.kind!.name}',
    if (error.uri != null) 'Source: ${error.uri}',
    'Transport: $transport',
    'Last listed: ${listed == null ? 'never' : _utc(listed)}',
    'App: $version',
  ].join('\n');
}

String _utc(int epoch) {
  final t = DateTime.fromMillisecondsSinceEpoch(epoch * 1000, isUtc: true);
  String two(int n) => n.toString().padLeft(2, '0');
  return '${t.year}-${two(t.month)}-${two(t.day)} '
      '${two(t.hour)}:${two(t.minute)}:${two(t.second)}Z';
}

/// Whether [FrameErrorLine]s below offer their details. The car display
/// turns them off: a glance is all it gets, and it can't copy.
class FrameErrorDetailsScope extends InheritedWidget {
  const FrameErrorDetailsScope({
    super.key,
    required this.enabled,
    required super.child,
  });

  final bool enabled;

  /// On unless a scope above turns it off.
  static bool enabledOf(BuildContext context) =>
      context
          .dependOnInheritedWidgetOfExactType<FrameErrorDetailsScope>()
          ?.enabled ??
      true;

  @override
  bool updateShouldNotify(FrameErrorDetailsScope old) => enabled != old.enabled;
}

/// [error]'s message in the overlay's red. Unless a [FrameErrorDetailsScope]
/// turns details off, it ends in an underlined `Details` and is a button
/// opening [showFrameErrorDetails].
class FrameErrorLine extends StatelessWidget {
  const FrameErrorLine({super.key, required this.error});

  final FrameError error;

  @override
  Widget build(BuildContext context) {
    final details = FrameErrorDetailsScope.enabledOf(context);
    final style = infoTextStyle.copyWith(color: kInfoErrorColor);
    final text = Text.rich(
      TextSpan(
        children: [
          TextSpan(text: error.message),
          if (details) ...[
            const TextSpan(text: '  '),
            TextSpan(
              text: 'Details',
              style: style.copyWith(
                decoration: TextDecoration.underline,
                decorationColor: kInfoErrorColor,
              ),
            ),
          ],
        ],
      ),
      textDirection: TextDirection.ltr,
      style: style,
    );
    final box = InfoBox(child: text);
    if (!details) return box;
    return Semantics(
      button: true,
      child: MouseRegion(
        cursor: SystemMouseCursors.click,
        child: GestureDetector(
          key: const Key('frameError'),
          behavior: HitTestBehavior.opaque,
          onTap: () => showFrameErrorDetails(context, error),
          child: ConstrainedBox(
            constraints: const BoxConstraints(minHeight: 48, minWidth: 48),
            child: Align(
              alignment: Alignment.centerRight,
              widthFactor: 1,
              heightFactor: 1,
              child: box,
            ),
          ),
        ),
      ),
    );
  }
}

/// The app's version line, for the report.
Future<String> appVersion() async =>
    versionLine(await PackageInfo.fromPlatform());

/// Opens [FrameErrorDetails]: a bottom sheet on a phone, a dialog when the
/// window is at least [kFrameErrorDialogMinWidth] wide.
Future<void> showFrameErrorDetails(
  BuildContext context,
  FrameError error,
) async {
  if (Navigator.maybeOf(context) == null) return;
  final details = Theme(
    data: ThemeData.dark(),
    child: FrameErrorDetails(error: error),
  );
  if (MediaQuery.sizeOf(context).width >= kFrameErrorDialogMinWidth) {
    await showDialog<void>(
      context: context,
      builder: (context) => Dialog(
        backgroundColor: const Color(0xFF181C20),
        child: ConstrainedBox(
          constraints: const BoxConstraints(maxWidth: 640),
          child: details,
        ),
      ),
    );
    return;
  }
  await showModalBottomSheet<void>(
    context: context,
    isScrollControlled: true,
    useSafeArea: true,
    backgroundColor: const Color(0xFF181C20),
    constraints: BoxConstraints(
      maxHeight: MediaQuery.sizeOf(context).height * 0.8,
    ),
    builder: (context) => details,
  );
}

/// [error]'s message as the title, its [frameErrorReport] as selectable
/// monospace text, and a Copy button.
class FrameErrorDetails extends StatefulWidget {
  const FrameErrorDetails({super.key, required this.error, this.version});

  final FrameError error;

  /// The app's version line; [appVersion] when `null`.
  final Future<String>? version;

  @override
  State<FrameErrorDetails> createState() => _FrameErrorDetailsState();
}

class _FrameErrorDetailsState extends State<FrameErrorDetails> {
  late final Future<String> _version = (widget.version ?? appVersion())
      .catchError((Object _) => 'unknown version');

  /// The report was just copied: the button says so (a snack bar on the
  /// screen's scaffold would sit behind this sheet's scrim).
  bool _copied = false;

  Future<void> _copy(String report) async {
    await Clipboard.setData(ClipboardData(text: report));
    if (mounted) setState(() => _copied = true);
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return SafeArea(
      child: Padding(
        key: const Key('frameErrorDetails'),
        padding: const EdgeInsets.fromLTRB(16, 12, 16, 16),
        child: FutureBuilder<String>(
          future: _version,
          builder: (context, snapshot) {
            final report = frameErrorReport(
              widget.error,
              version: snapshot.data ?? '…',
            );
            return Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              mainAxisSize: MainAxisSize.min,
              children: [
                Text(widget.error.message, style: theme.textTheme.titleMedium),
                const SizedBox(height: 12),
                Flexible(
                  child: SingleChildScrollView(
                    child: SelectableText(
                      report,
                      key: const Key('frameErrorReport'),
                      style: theme.textTheme.bodySmall?.copyWith(
                        fontFamily: 'NotoSansMono',
                      ),
                    ),
                  ),
                ),
                const SizedBox(height: 8),
                Align(
                  alignment: Alignment.centerRight,
                  child: TextButton.icon(
                    key: const Key('copyFrameError'),
                    onPressed: snapshot.hasData ? () => _copy(report) : null,
                    icon: Icon(_copied ? Icons.check : Icons.copy),
                    label: Text(_copied ? 'Copied' : 'Copy'),
                  ),
                ),
              ],
            );
          },
        ),
      ),
    );
  }
}
