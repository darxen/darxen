import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';
import 'package:package_info_plus/package_info_plus.dart';
import 'package:url_launcher/url_launcher.dart';

import '../src/app_navigation.dart';
import '../src/licenses.dart' show appIconAsset;
import '../src/updates.dart';

/// The commit a release was built from: `--dart-define=DARXEN_COMMIT=…`
/// (tools/build-web.sh, app/README.md "Release builds").
const darxenCommit = String.fromEnvironment('DARXEN_COMMIT');

const privacyUrl = 'https://darxen.org/privacy';
const websiteUrl = 'https://darxen.org';
const sourceUrl = 'https://github.com/darxen/darxen';

const aboutDescription = 'A NEXRAD weather radar viewer.';

const dataNotice =
    'Radar data and warnings from the National Weather Service '
    '(weather.gov). Darxen is not affiliated with or endorsed by NOAA or the '
    'NWS, and is not a source of official forecasts or warnings.';

/// LICENSE-MIT's copyright line, and the licenses.
const aboutLegalese =
    'Copyright 2026 Katie Wells\nLicensed under MIT or Apache-2.0.';

const _background = Color(0xFF15191D);
const _textColor = Color(0xFFD0D4D8);
const _dimColor = Color(0xFF8A939C);

/// "Version 0.1.0 (10)", and the commit when the build has one.
String versionLine(PackageInfo info, {String commit = darxenCommit}) {
  final build = info.buildNumber.isEmpty ? '' : ' (${info.buildNumber})';
  final from = commit.isEmpty ? '' : ' · $commit';
  return 'Version ${info.version}$build$from';
}

/// Darxen's version, the data notice, the desktop app's updates (when it
/// has them, from [UpdateScope]), links to the privacy policy, website and
/// source, and the open-source licenses.
class AboutPage extends StatefulWidget {
  const AboutPage({super.key});

  @override
  State<AboutPage> createState() => _AboutPageState();
}

class _AboutPageState extends State<AboutPage> {
  late final Future<PackageInfo> _info = PackageInfo.fromPlatform();

  Future<void> _open(String url) async {
    var opened = false;
    try {
      opened = await launchUrl(
        Uri.parse(url),
        mode: LaunchMode.externalApplication,
      );
    } on PlatformException {
      opened = false;
    }
    if (opened || !mounted) return;
    // No browser: show the address to copy.
    ScaffoldMessenger.of(context).showSnackBar(
      SnackBar(
        content: SelectableText(url),
        action: SnackBarAction(
          label: 'Copy',
          onPressed: () => Clipboard.setData(ClipboardData(text: url)),
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final updates = UpdateScope.maybeOf(context);
    return Scaffold(
      backgroundColor: _background,
      appBar: AppBar(
        title: const Text('About Darxen'),
        backgroundColor: _background,
        foregroundColor: _textColor,
      ),
      body: FutureBuilder<PackageInfo>(
        future: _info,
        builder: (context, snapshot) {
          final info = snapshot.data;
          final version = info == null ? '' : versionLine(info);
          return SingleChildScrollView(
            padding: const EdgeInsets.symmetric(vertical: 24),
            child: Center(
              child: ConstrainedBox(
                constraints: const BoxConstraints(maxWidth: 480),
                child: Column(
                  children: [
                    Image.asset(appIconAsset, width: 72, height: 72),
                    const SizedBox(height: 12),
                    Text(
                      'Darxen',
                      style: theme.textTheme.headlineSmall?.copyWith(
                        color: _textColor,
                      ),
                    ),
                    const SizedBox(height: 4),
                    Text(
                      version,
                      key: const Key('aboutVersion'),
                      style: const TextStyle(color: _dimColor),
                    ),
                    const SizedBox(height: 16),
                    const Padding(
                      padding: EdgeInsets.symmetric(horizontal: 16),
                      child: Column(
                        children: [
                          Text(
                            aboutDescription,
                            textAlign: TextAlign.center,
                            style: TextStyle(color: _textColor),
                          ),
                          SizedBox(height: 12),
                          Text(
                            dataNotice,
                            textAlign: TextAlign.center,
                            style: TextStyle(color: _dimColor, fontSize: 13),
                          ),
                        ],
                      ),
                    ),
                    if (updates != null && updates.available) ...[
                      const SizedBox(height: 16),
                      UpdatesSection(controller: updates),
                    ],
                    const SizedBox(height: 16),
                    _link('Privacy policy', privacyUrl),
                    _link('Website', websiteUrl),
                    _link('Source code', sourceUrl),
                    ListTile(
                      key: const Key('aboutLicenses'),
                      title: const Text(
                        'Open-source licenses',
                        style: TextStyle(color: _textColor),
                      ),
                      trailing: const Icon(
                        Icons.chevron_right,
                        color: _dimColor,
                      ),
                      onTap: () => openLicenses(context),
                    ),
                  ],
                ),
              ),
            ),
          );
        },
      ),
    );
  }

  Widget _link(String label, String url) => ListTile(
    key: ValueKey('aboutLink-$label'),
    title: Text(label, style: const TextStyle(color: _textColor)),
    subtitle: Text(url, style: const TextStyle(color: _dimColor)),
    trailing: const Icon(Icons.open_in_new, size: 18, color: _dimColor),
    onTap: () => _open(url),
  );
}

/// Opens [AboutPage], at its own address where the app has them.
void openAbout(BuildContext context) => _openPage(
  context,
  (navigation) => navigation.openAbout(),
  const AboutPage(),
);

/// Opens [LicensesPage], likewise.
void openLicenses(BuildContext context) => _openPage(
  context,
  (navigation) => navigation.openLicenses(),
  const LicensesPage(),
);

void _openPage(
  BuildContext context,
  void Function(AppNavigation) open,
  Widget page,
) {
  final navigation = AppNavigation.maybeOf(context);
  if (navigation != null) return open(navigation);
  Navigator.of(context).push(MaterialPageRoute<void>(builder: (_) => page));
}

/// The open-source licenses, under Darxen's name, version and copyright.
class LicensesPage extends StatefulWidget {
  const LicensesPage({super.key});

  @override
  State<LicensesPage> createState() => _LicensesPageState();
}

class _LicensesPageState extends State<LicensesPage> {
  late final Future<PackageInfo> _info = PackageInfo.fromPlatform();

  @override
  Widget build(BuildContext context) => FutureBuilder<PackageInfo>(
    future: _info,
    builder: (context, snapshot) {
      final info = snapshot.data;
      return LicensePage(
        applicationName: 'Darxen',
        applicationVersion: info == null ? '' : versionLine(info),
        applicationIcon: Padding(
          padding: const EdgeInsets.all(8),
          child: Image.asset(appIconAsset, width: 48, height: 48),
        ),
        applicationLegalese: aboutLegalese,
      );
    },
  );
}

/// The updater's state in words: "Up to date (checked 2:14 PM)",
/// "Downloading 0.1.2… 40%", "0.1.2 is ready: it starts next time".
/// [time] formats a check's time.
String updateStateText(UpdateStatus status, String Function(DateTime) time) {
  final checked = status.checkedAtEpoch == null
      ? null
      : time(
          DateTime.fromMillisecondsSinceEpoch(
            status.checkedAtEpoch!.toInt() * 1000,
          ),
        );
  return switch (status.state) {
    UpdateState.unavailable => 'Updates aren\'t available in this build',
    UpdateState.idle when checked == null => 'Not checked yet',
    UpdateState.idle => 'Up to date (checked $checked)',
    UpdateState.checking => 'Checking for updates…',
    UpdateState.downloading =>
      'Downloading ${status.version}… ${status.percent}%',
    UpdateState.ready => '${status.version} is ready: it starts next time',
    UpdateState.manualDownload =>
      '${status.version} is out. This copy can\'t update itself, so '
          'download the new one from its release page.',
    UpdateState.failed => status.message,
  };
}

/// "2:14 PM" today, else "Dec 14, 2:14 PM", in local time.
String checkTime(BuildContext context, DateTime at, {DateTime? now}) {
  final local = at.toLocal();
  final today = (now ?? DateTime.now()).toLocal();
  final l10n = MaterialLocalizations.of(context);
  final time = l10n.formatTimeOfDay(TimeOfDay.fromDateTime(local));
  final sameDay =
      local.year == today.year &&
      local.month == today.month &&
      local.day == today.day;
  return sameDay ? time : '${l10n.formatShortMonthDay(local)}, $time';
}

/// About's "Updates": the installed version, what the updater is doing,
/// the new version's notes, "Check now" / "Restart now", and the
/// automatic-checks switch.
class UpdatesSection extends StatelessWidget {
  const UpdatesSection({super.key, required this.controller});

  final UpdateController controller;

  @override
  Widget build(BuildContext context) {
    final status = controller.status!;
    final ready = status.state == UpdateState.ready;
    final manual = status.state == UpdateState.manualDownload;
    final hasNotes = (ready || manual) && status.notes.trim().isNotEmpty;
    return Padding(
      key: const Key('aboutUpdates'),
      padding: const EdgeInsets.symmetric(horizontal: 16),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          const Text(
            'Updates',
            style: TextStyle(color: _textColor, fontWeight: FontWeight.w600),
          ),
          const SizedBox(height: 4),
          Text(
            'Installed: ${status.current}',
            style: const TextStyle(color: _dimColor),
          ),
          Text(
            updateStateText(status, (at) => checkTime(context, at)),
            key: const Key('updateState'),
            style: const TextStyle(color: _textColor),
          ),
          if (hasNotes) ...[
            const SizedBox(height: 8),
            Text(
              status.notes.trim(),
              key: const Key('updateNotes'),
              style: const TextStyle(color: _dimColor, fontSize: 13),
            ),
          ],
          const SizedBox(height: 4),
          Wrap(
            spacing: 8,
            children: [
              if (!ready)
                TextButton(
                  key: const Key('updateCheckNow'),
                  style: TextButton.styleFrom(
                    disabledForegroundColor: _dimColor,
                  ),
                  onPressed: controller.canCheck ? controller.checkNow : null,
                  child: const Text('Check now'),
                ),
              if (ready)
                TextButton(
                  key: const Key('updateRestart'),
                  onPressed: () => restartWithMessage(context, controller),
                  child: const Text('Restart now'),
                ),
              if (manual)
                TextButton(
                  key: const Key('updateDownload'),
                  onPressed: () => openUpdateUrl(context, status.url),
                  child: const Text('Download'),
                ),
            ],
          ),
          SwitchListTile(
            key: const Key('updateAutomatic'),
            contentPadding: EdgeInsets.zero,
            title: const Text(
              'Check for updates automatically',
              style: TextStyle(color: _textColor),
            ),
            value: controller.automatic,
            onChanged: controller.setAutomatic,
          ),
        ],
      ),
    );
  }
}
