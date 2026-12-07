import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';
import 'package:package_info_plus/package_info_plus.dart';
import 'package:url_launcher/url_launcher.dart';

import '../src/licenses.dart' show appIconAsset;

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

/// Darxen's version, the data notice, links to the privacy policy, website
/// and source, and the open-source licenses.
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
                      onTap: () => showLicensePage(
                        context: context,
                        applicationName: 'Darxen',
                        applicationVersion: version,
                        applicationIcon: Padding(
                          padding: const EdgeInsets.all(8),
                          child: Image.asset(
                            appIconAsset,
                            width: 48,
                            height: 48,
                          ),
                        ),
                        applicationLegalese: aboutLegalese,
                      ),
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
