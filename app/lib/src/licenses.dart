import 'dart:convert';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';

/// Where the bundled license texts are (tools/update-licenses.sh).
const darxenLicenseAsset = 'assets/licenses/darxen.txt';
const rustLicensesAsset = 'assets/licenses/rust.json';
const fontLicenseAsset = 'assets/fonts/OFL.txt';

/// The app icon, for the About screen.
const appIconAsset = 'assets/icon/darxen-192.png';

/// The package name the map and radar data credits are listed under.
const dataCreditsPackage = 'Map and radar data';

/// Where the map overlays and radar data come from: all U.S. Government
/// works, so credits rather than licenses.
const dataCredits = [
  'State and county boundaries: U.S. Census Bureau cartographic boundary '
      'files. U.S. Government work, public domain.',
  'Cities, highways and rivers: the National Weather Service AWIPS map '
      'database. U.S. Government work, public domain.',
  'Radar site locations: NOAA NCEI Historical Observing Metadata Repository '
      '(HOMR). U.S. Government work, public domain.',
  'ZIP code locations: U.S. Census Bureau Gazetteer files (ZIP Code '
      'Tabulation Areas). U.S. Government work, public domain.',
  'Radar products and warnings: the National Weather Service. U.S. '
      'Government work, public domain.',
];

/// Adds Darxen's license, the font's, the data credits and the Rust
/// crates' licenses to [LicenseRegistry], for the license page. They load
/// only when that page asks.
void registerLicenses({AssetBundle? bundle}) {
  LicenseRegistry.addLicense(() => licenseEntries(bundle ?? rootBundle));
}

/// The entries [registerLicenses] adds, read from [bundle].
Stream<LicenseEntry> licenseEntries(AssetBundle bundle) async* {
  yield LicenseEntryWithLineBreaks(const [
    'Darxen',
  ], await bundle.loadString(darxenLicenseAsset));
  yield LicenseEntryWithLineBreaks(const [
    'Noto Sans Mono',
  ], await bundle.loadString(fontLicenseAsset));
  for (final credit in dataCredits) {
    yield LicenseEntryWithLineBreaks(const [dataCreditsPackage], credit);
  }
  yield* Stream.fromIterable(
    rustLicenseEntries(await bundle.loadString(rustLicensesAsset)),
  );
}

/// One entry per license text in cargo-about's JSON, listing the crates
/// that use it.
List<LicenseEntry> rustLicenseEntries(String json) {
  final licenses = (jsonDecode(json) as Map<String, dynamic>)['licenses'];
  return [
    for (final license in licenses as List<dynamic>)
      LicenseEntryWithLineBreaks(
        {
          for (final use in license['used_by'] as List<dynamic>)
            use['crate']['name'] as String,
        }.toList(),
        license['text'] as String,
      ),
  ];
}
