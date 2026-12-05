import 'package:material_ui/material_ui.dart';

import '../src/clock.dart';
import '../src/site_status.dart';
import 'radar_info_overlay.dart' show InfoBox, infoTextStyle, kInfoTextColor;

/// Widest the status note grows before it is cut with an ellipsis.
const kNoticeLineMaxWidth = 520.0;

/// One status line naming the radar's state and, cut to one line with an
/// ellipsis, its notice: `No recent scans · KTBW: "WILL BE OFFLINE …"`. It
/// is underlined: a tap or click opens the full text with its line breaks
/// ([showSiteNotice]).
class NoticeLine extends StatelessWidget {
  const NoticeLine({
    super.key,
    required this.text,
    required this.status,
    this.color = kInfoTextColor,
  });

  final String text;
  final SiteStatusDto status;
  final Color color;

  @override
  Widget build(BuildContext context) {
    return MouseRegion(
      cursor: SystemMouseCursors.click,
      child: GestureDetector(
        key: const Key('statusNotice'),
        behavior: HitTestBehavior.opaque,
        onTap: () => showSiteNotice(context, status),
        child: ConstrainedBox(
          constraints: const BoxConstraints(maxWidth: kNoticeLineMaxWidth),
          child: InfoBox(
            child: Text(
              text,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              textDirection: TextDirection.ltr,
              style: infoTextStyle.copyWith(
                color: color,
                decoration: TextDecoration.underline,
                decorationColor: color,
              ),
            ),
          ),
        ),
      ),
    );
  }
}

/// A site's notice in full, selectable, with its date, and the radar's
/// operating state.
class SiteNoticeSheet extends StatelessWidget {
  const SiteNoticeSheet({super.key, required this.status});

  final SiteStatusDto status;

  @override
  Widget build(BuildContext context) {
    final now = clock.now().millisecondsSinceEpoch ~/ 1000;
    final ftm = status.ftm;
    final gsm = status.gsm;
    final theme = Theme.of(context);
    final facts = [
      if (ftm != null)
        'Issued ${noticeDate(ftm.issuedEpoch.toInt())} ${_hhmm(ftm.issuedEpoch.toInt())}Z · ${noticeAge(ftm.issuedEpoch.toInt(), now)}',
      ?status.headline,
      if (gsm != null && gsm.summary.isNotEmpty) gsm.summary,
    ];
    return SafeArea(
      child: Padding(
        key: const Key('noticeSheet'),
        padding: const EdgeInsets.fromLTRB(16, 12, 16, 16),
        child: SingleChildScrollView(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            mainAxisSize: MainAxisSize.min,
            children: [
              Text(
                '${status.site} radar notice',
                style: theme.textTheme.titleMedium,
              ),
              const SizedBox(height: 8),
              for (final fact in facts)
                Text(fact, style: theme.textTheme.bodyMedium),
              const SizedBox(height: 12),
              SelectableText(
                ftm?.text ?? 'No notice from this radar.',
                style: theme.textTheme.bodySmall?.copyWith(
                  fontFamily: 'NotoSansMono',
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

String _hhmm(int epoch) {
  final t = DateTime.fromMillisecondsSinceEpoch(epoch * 1000, isUtc: true);
  return '${t.hour.toString().padLeft(2, '0')}:${t.minute.toString().padLeft(2, '0')}';
}

/// Opens [SiteNoticeSheet] (when there is a navigator: not on the car
/// display).
Future<void> showSiteNotice(BuildContext context, SiteStatusDto status) async {
  if (Navigator.maybeOf(context) == null) return;
  await showModalBottomSheet<void>(
    context: context,
    isScrollControlled: true,
    useSafeArea: true,
    backgroundColor: const Color(0xFF181C20),
    constraints: BoxConstraints(
      maxHeight: MediaQuery.sizeOf(context).height * 0.8,
      maxWidth: 640,
    ),
    builder: (context) => Theme(
      data: ThemeData.dark(),
      child: SiteNoticeSheet(status: status),
    ),
  );
}
