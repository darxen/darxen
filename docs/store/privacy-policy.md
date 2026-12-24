<!--
Draft text for https://darxen.org/privacy (web/site/public/privacy.html).
Check the six outside links, then copy the text into the HTML page. Keep
this file and the page in step: update both, with a new "Last updated" date,
before any release that changes what the app sends or stores (for example
in-app crash reporting), or the analytics on darxen.org and app.darxen.org.
-->

# Darxen privacy policy

Last updated: Dec 24, 2026

Darxen is a free, open-source weather radar viewer, made by Katie Wells.
This policy covers:
- the Darxen Android app, including Android Auto;
- the Darxen desktop apps for Linux and Windows;
- the web version at app.darxen.org;
- this site, darxen.org.

## The short version

- **No sign-up.** Darxen has no account, sign-in or registration.
- **No ads, no tracking.** Darxen shows no ads, and contains no advertising
  or tracking code. Nothing follows you across other apps or websites.
- **Simple visit counts on the web.** The websites count visits without
  cookies, to tell whether they're working. The Android app contains no
  analytics. See "Usage and crash information" below.
- **Nothing sent to us.** Darxen doesn't send us any personal information, and
  we don't sell or share any.
- **Location stays with you.** If you let Darxen use your location, it's used
  on your device and isn't sent anywhere.

## Your location

Location is optional; Darxen works without it. If you allow it, Darxen uses
your device's location, precise or approximate, whichever you choose in
Android's prompt or your browser's. It uses that location on your device to:

- pick the radar nearest to you;
- show where you are on the map;
- in Android Auto, switch to a nearer radar as you drive;
- if a future version offers warning alerts, check whether you're inside a
  warning. Darxen downloads the warnings for the whole country and checks
  them on your device, so this doesn't send your location anywhere either.

Your location is never included in any request Darxen makes. Darxen
doesn't save it either: it only remembers whether you said yes or no. You can
turn location off at any time:
- **Android:** in Settings → Apps → Darxen → Permissions;
- **browser:** in your browser's site settings.

## What Darxen keeps on your device

Darxen saves your settings and recent choices, such as the radar you last
viewed, so it opens the way you left it. That includes whether you allowed
location (never the location itself) and, on the desktop, whether to check
for updates automatically.

It also keeps a cache of downloaded radar data, so it doesn't download the
same scans twice. The desktop apps also keep a downloaded update until it's
installed.

This stays on your device, or in your browser's storage for the web version,
and is never sent anywhere. To remove it:
- **Android:** clear the app's storage, or uninstall it;
- **Linux and Windows:** uninstalling leaves your settings and the radar
  cache in your user folder; delete Darxen's folders there to remove them;
- **web:** clear the site data for app.darxen.org.

## Who Darxen talks to

To show radar and warnings, Darxen downloads public weather data. Each request
asks for things like a radar site and product (for example "KTBW
reflectivity") and contains nothing about you.

Like any internet request, it reveals your device's IP address and the time to
the server that answers it. It also sends a "user agent" naming Darxen and its
version. The servers Darxen uses are:

- **The National Weather Service's data server** (tgftp.nws.noaa.gov): the
  radar data. If HTTPS fails, Darxen falls back to FTP. It logs in to FTP
  anonymously, with Darxen's own address as the password, not yours.
- **Amazon Web Services** (unidata-nexrad-level3.s3.amazonaws.com): HD
  radar data, from a public archive of National Weather Service radar that
  Unidata keeps on Amazon's servers.
- **The National Weather Service API** (api.weather.gov): active and recent
  warnings.
- **The Iowa Environmental Mesonet** at Iowa State University
  (mesonet.agron.iastate.edu): some past warnings.
- **Cloudflare** (web version, and the desktop apps' update checks): serves
  the web app at app.darxen.org and this site. It also relays the web app's
  radar requests to the National Weather Service, since browsers can't fetch
  that data directly, and sends the desktop apps' update checks on to GitHub.
  Cloudflare processes IP addresses to deliver and protect these sites. We
  don't keep request logs.
- **GitHub** (github.com, desktop apps only): the Linux and Windows apps check
  for new versions of Darxen a minute after they start and every 12 hours
  after that, at darxen.org, which sends the check on to GitHub, where
  Darxen's releases are. When there is a new version, they download it from
  GitHub. The check names the version you have and whether it's the Linux or
  Windows app, and nothing about you. You can turn automatic checks off in
  About Darxen.

## Usage and crash information

- **Websites.** darxen.org and app.darxen.org use Cloudflare Web Analytics.
  It counts page views, where visitors came from, and how fast pages load.
  It uses no cookies, doesn't fingerprint your browser, and doesn't track you
  across sites. We only see totals, never individual visitors. The web app's
  address names the radar and product on screen (`/KTLX/N0Q`), so the totals
  include how often each is viewed. It doesn't contain your location, though
  the radar may be the one nearest you.
- **Android app.** The app contains no analytics or crash-reporting code.
  Google Play gives us crash and "app not responding" reports, without your
  identity. It only does so if you've allowed Android to share usage and
  diagnostics data with Google; that's a setting on your phone, governed by
  Google's privacy policy.
- **Future changes.** If Darxen ever adds its own crash or error reporting, it
  will be described here, and in the app's Data safety section on Google
  Play, before it ships.

These organisations run their own servers under their own privacy policies:

- National Weather Service: https://www.weather.gov/privacy
- NOAA: https://www.noaa.gov/protecting-your-privacy
- Cloudflare: https://www.cloudflare.com/privacypolicy/
- Amazon Web Services: https://aws.amazon.com/privacy/
- Google (Play and Android diagnostics): https://policies.google.com/privacy
- GitHub: https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement

Darxen is not affiliated with or endorsed by NOAA, the National Weather
Service, Iowa State University, Unidata, Amazon, Cloudflare or GitHub.

## Android permissions

- **Internet:** to download radar data and warnings.
- **Location** (optional, precise or approximate): see "Your location"
  above.
- **Android Auto build only:** permission to draw the radar map on the car's
  screen. This doesn't give Darxen access to any personal data.

## Children

Darxen isn't directed at children under 13. It doesn't collect personal
information from anyone, children included.

## Changes to this policy

If Darxen's handling of data changes, this page will be updated first, with a
new date at the top. Changes that affect what Darxen sends will also be
mentioned in the app's release notes.

## Contact

Questions about this policy: <privacy@darxen.org>. Darxen's source code is public at
https://github.com/darxen/darxen, so you can check what it does.
