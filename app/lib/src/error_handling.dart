import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:material_ui/material_ui.dart'
    show MaterialLocalizations, SelectionArea;

import '../widgets/radar_info_overlay.dart'
    show InfoBox, infoTextStyle, kInfoErrorColor, kInfoTextColor;

/// Where [installErrorHandling] writes: `debugPrint` by default, which
/// reaches stdout on desktop, the console on the web and logcat on Android
/// (the car's engine too), in every build mode.
typedef ErrorLog = void Function(String message);

/// Logs every uncaught error, and shows a widget that threw as
/// [CopyableErrorWidget] instead of Flutter's red (debug) or grey (release)
/// box. Called first by both entry points (`main` and `carMain`).
///
/// * Widget, layout and paint errors ([FlutterError.onError]): each new
///   error in full; the same error again (a widget rebuilt while still
///   broken) as one line. Flutter's own handler reports only the first
///   error of the process in full.
/// * Uncaught async errors ([PlatformDispatcher.onError]): the error and
///   its stack.
void installErrorHandling({ErrorLog? log}) {
  final write = log ?? (message) => debugPrint(message);
  String? last;
  FlutterError.onError = (details) {
    final summary = details.exceptionAsString();
    if (summary == last) {
      write('Darxen error (again): ${details.summary}');
      return;
    }
    last = summary;
    write(
      'Darxen error:\n${details.toString().trimRight()}\n${details.stack ?? ''}'
          .trimRight(),
    );
  };
  PlatformDispatcher.instance.onError = (error, stack) {
    write('Darxen uncaught error: $error\n$stack'.trimRight());
    return true;
  };
  ErrorWidget.builder = (details) => CopyableErrorWidget(details: details);
}

/// A widget that failed to build: the error on a dark box, readable at a
/// glance, with a Copy button for the full report (the message and stack).
///
/// It may be built anywhere, even without a `Directionality` or `Overlay`
/// above (as [ErrorWidget] is): it brings its own direction, and the text is
/// selectable inside an app (see [_selectable]).
class CopyableErrorWidget extends StatelessWidget {
  const CopyableErrorWidget({super.key, required this.details});

  final FlutterErrorDetails details;

  /// What Copy puts on the clipboard.
  String get report =>
      '${details.exceptionAsString()}\n\n${details.stack ?? ''}'.trimRight();

  /// The longest message shown; Copy has it all.
  static const maxLines = 8;

  /// [SelectionArea] needs an `Overlay`, a `MediaQuery` and the Material
  /// localizations above; without them it would throw, and this widget
  /// stands in for widgets that threw.
  Widget _selectable(BuildContext context, Widget text) =>
      Overlay.maybeOf(context) == null ||
          MediaQuery.maybeOf(context) == null ||
          Localizations.of<MaterialLocalizations>(
                context,
                MaterialLocalizations,
              ) ==
              null
      ? text
      : SelectionArea(child: text);

  @override
  Widget build(BuildContext context) {
    final message = Text(
      details.exceptionAsString(),
      key: const Key('errorMessage'),
      maxLines: maxLines,
      overflow: TextOverflow.ellipsis,
      style: infoTextStyle.copyWith(color: kInfoErrorColor),
    );
    return Directionality(
      textDirection: TextDirection.ltr,
      child: ClipRect(
        child: InfoBox(
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              _selectable(context, message),
              const SizedBox(height: 4),
              GestureDetector(
                key: const Key('copyError'),
                behavior: HitTestBehavior.opaque,
                onTap: () => Clipboard.setData(ClipboardData(text: report)),
                child: Text(
                  'Copy',
                  style: infoTextStyle.copyWith(
                    color: kInfoTextColor,
                    decoration: TextDecoration.underline,
                  ),
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}
