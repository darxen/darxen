# Ready to implement

## Storm reports

**Goal.** Draw the NWS's Local Storm Reports (LSRs) over the radar: what spotters, emergency managers, weather stations and the public saw on the ground, such as wind damage, hail size, flooding and tornadoes. Radar and warnings say what's likely; a report says what happened. Each is an icon at its place, with the details on a tap or hover. A report shows in the loop from the time it happened. Example: Tallahassee's report of 2026-12-23, "Tstm Wnd Dmg, 1 W Enigma, 19:42Z: Berrien County EM reported a mobile home sliding off its blocks from wind", issued at 19:43Z.

**Sources.** IEM first, `api.weather.gov` when IEM fails. Both parse to the same `StormReport`, so nothing after the parsers cares which one answered. Both send `Access-Control-Allow-Origin: *`, so the web app needs no proxy.

1. **IEM:** `https://mesonet.agron.iastate.edu/geojson/lsr.geojson`
   - **Query:** `sts=…Z&ets=…Z` (both filter on event time) plus `west`, `east`, `south`, `north`. Use a box around the radar, 6° of latitude and 8° of longitude each way, rounded outward to whole degrees. The box is documented but wasn't tried in planning; check it first. Nationwide, 9 hours was 725 reports and 350 KB, too much to poll on a phone.
   - **Properties used:** `typetext`, `magnitude` (a string, may be empty), `unit`, `qualifier` (`M` measured, `E` estimated, `U` unknown, any case), `valid` (UTC), `lat`, `lon`, `city`, `county`, `state`, `source`, `remark`, `wfo`, `product_id` (its first 12 digits are the issue time, UTC).
   - It also serves past events, so archive replays use it alone.
2. **NWS API:** `https://api.weather.gov/products?type=LSR&start=…Z` lists bulletins by issue time, nationwide (3 hours was 141 bulletins, 55 KB). Then `/products/{id}` gives each one's `productText`.
   - **Only nearby offices:** keep bulletins whose `issuingOffice` is within 700 km of the radar (13–22 offices at the sites checked). Reports lie up to about 390 km from their office, 99% within 245 km. Fetch at most 4 at a time, newest first.
   - **An issued bulletin never changes,** so remember the ids already read and fetch only new ones.
   - **Office positions:** a new `crates/darxen_core/data/forecast_offices.csv` (`issuingOffice`, lat, lon), from IEM's `geojson/network/WFO.geojson`. Most ids are `K` plus the three letters. The exceptions are `PAFC`, `PAFG`, `PAJK`, `PHFO`, `PGUM` and `TJSJ`; that file already lists them in the four-letter form.

**When to fall back.**
- Give an IEM request 10 seconds, then use the NWS in the same poll. During planning, IEM's requests first took 20 s and then stopped connecting for several minutes, from one machine; the cause isn't known. A stalled request must not hold up the layer.
- After an IEM failure, stay on the NWS for 10 minutes before trying IEM again, so an outage doesn't cost 10 seconds on every poll.
- If both fail, keep the reports already loaded and retry at the next poll. No error over the map.

**The bulletin parser** (`parse_lsr_bulletin`). Plain fixed-width text, parsed by column, not by splitting on spaces. A prototype read all 81 reports in 45 bulletins. 73 were recent enough to be in IEM's data too, and every one matched it on time, type, position, place, county, state and source.
- **Header:** the line `243 PM EST Wed Dec 23 2026` gives the time zone for every report in the bulletin. Map the abbreviation to a fixed offset: EST/EDT, CST/CDT, MST/MDT, PST/PDT, AKST/AKDT, HST, AST, ChST (UTC+10) and SST (UTC−11), any case. Reject a bulletin with an unknown zone: a wrong time is worse than no report.
- **Reports** start at a line matching `^\d{4} [AP]M ` (`0242 PM`). Header times have no leading zero, so also require `AM`/`PM` at column 5, a position at column 53, and a date on the next line.

  | Line | Columns (from 0) | Field |
  |---|---|---|
  | 1 | 0–11 | local time |
  | 1 | 12–28 | event |
  | 1 | 29–52 | place |
  | 1 | 53– | `31.41N 83.35W` |
  | 2 | 0–11 | date, `MM/DD/YYYY` |
  | 2 | 12–28 | magnitude, `M0.70 inch`: qualifier, value, unit |
  | 2 | 29–47 | county |
  | 2 | 48–49 | state |
  | 2 | 53– | source |

- **Remarks** are the indented lines up to the next report, with line breaks joined by spaces. Stop at `&&`.
- "Corrected" and "…Summary" bulletins have the same layout.

**Merging.** Corrections and end-of-day summaries repeat reports: 73 sets of repeats in one day of IEM data. Two reports are the same when their kind, time and position (to 0.01°) match. Keep the one issued last. Leave the source feed and office out of the key, so a report read from both feeds appears once.

**Kinds.** Match the event name, ignoring case. Don't use IEM's one-letter `type`: `V` is an avalanche and `v` a coastal flood, and the NWS text has no such letter.

| Group | Event names | Shown at first | Stays for |
|---|---|---|---|
| Tornado | Tornado, Funnel Cloud, Waterspout | yes | 2 h |
| Wind | Tstm Wnd Dmg, Tstm Wnd Gst, Marine Tstm Wind | yes | 2 h |
| Hail | Hail, Marine Hail | yes | 2 h |
| Flood | Flash Flood, Flood, Coastal Flood, Storm Surge, Debris Flow | yes | 2 h |
| Winter | Snow, Heavy Snow, Sleet, Freezing Rain, Ice Storm, Blizzard | no | 12 h |
| Other | everything else: Rain, Lightning, Non-Tstm Wnd Gst/Dmg, High Sust Winds, Dust Storm, Tropical Storm, Hurricane, names not listed | no | 2 h |

Winter is off because it swamps the map: 683 of 1,024 reports nationwide on the day checked. An unknown name is kept in Other with its own text, never dropped.

**Time.** A frame at scan time `t` shows the reports with `t − stay ≤ event time ≤ t`. Reports often arrive late (that day around Tallahassee: from a minute to over an hour), so a new one also appears in older frames, at the time it happened. That's intended. The details give both times.

**Core** (`crates/darxen_core/src/storm_reports.rs`, modelled on `warnings.rs`):
- `StormReport { kind: ReportKind, event_name, magnitude: Option<Magnitude>, at: DateTime<Utc>, issued: DateTime<Utc>, location: LatLon, place, county, state, source, remark, office }`. `Magnitude { value, unit: MagnitudeUnit, basis: Measured | Estimated | Unknown }`.
- `ReportKind`, with `group() -> ReportGroup`; the group has the colour, stay and severity order.
- `parse_iem_reports(json)`, `parse_lsr_bulletin(text, issued)`, `parse_nws_product_list(json)`, and the URL builders.
- `ReportTimeline`: `extend` (merging as above), `active_at(t, groups)`, `prune_before(t)`.

**Bridge** (`app/rust/src/api/storm_reports.rs`): an opaque `StormReportSet`, like `WarningSet`. It ingests either feed, returns the bulletin ids still to fetch near a site, gives the shapes at a time around a site (position in km, group, colour, magnitude label), and hit-tests.

**App.**
- **`app/lib/src/storm_report_feed.dart`:** a `StormReportFeed` and `StormReportLayer`, following `WarningFeed` and `WarningLayer`: `cover` with the loop's span, polling only in the foreground, a `revision`, an inherited scope, and an IEM-only mode for replays.
  - Start the query at the oldest frame minus the longest stay among the groups switched on, so 2 hours unless Winter is on. Switching Winter on fetches further back.
  - Poll every 2 minutes, asking again for the whole span, since late reports carry old event times. Skip fetching while the layer is off.
  - A change of radar starts a new query and drops an answer still on its way for the old one.
- **Drawing** (`app/lib/widgets/storm_report_painter.dart`), above the storm cells: a filled rounded square, 18 px at any zoom, with the group's colour, a dark casing and a simple white glyph. The square keeps reports apart from the storm markers, whose hail is a triangle and rotation a circle. Glyphs are drawn as paths, not font characters. Overlapping reports draw the most severe group on top.
  - Once zoomed in enough for city labels, print the magnitude beside hail and wind gusts (`1.00"`, `62 mph`).
- **Details:** hovering shows a tooltip on desktop and web; a tap or click opens a sheet like the warnings' one. Both have the event with magnitude and "measured" or "estimated", when it happened and when it was reported (in the overlay's time zone), the place, county and state, the source, and the remark in full. The sheet also says "Preliminary report, NWS Tallahassee". Several reports under one tap are listed in one sheet, newest first.
- **Tap order:** radar site, then whichever of report or storm marker is nearer the tap (a tie goes to the report), then warning. In `_onTapUp` (`radar_viewport.dart`), and enable taps when only this layer is shown.
- **Switches:** a "Storm reports (R)" menu in the product toolbar, like `StormLayersMenu`: the whole layer, then the six groups. It can't live inside `StormLayersMenu`, which is hidden at TDWRs. `R` toggles the layer, and it's unused today. The layer starts on. Save it in `app_prefs.dart` as `v1.stormReports` and `v1.stormReportGroups`.
- **Not in this item:** the car, which shows no warnings either; the 3D view; notifications.

**CLI.** `darxen-render --storm-reports FILE` (IEM GeoJSON) and `--live-storm-reports`, drawn like the app's. `--live-storm-reports` with an archived loop asks IEM for that loop's times.

**Privacy policy.** Update `web/site/public/privacy.html` and `docs/store/privacy-policy.md` together, with a new date, and deploy before the release:
- IEM: "some past warnings" becomes storm reports and some past warnings.
- NWS API: add storm reports.
- Say that the storm report request names the area around the radar on screen, not the device's location.

Also credit IEM for the reports where the app lists its data sources (`app/lib/src/licenses.dart`).

**Tests.**
- **Parser:** real bulletins as fixtures: one report (LSRTAE 2026-12-23 19:43Z, the Enigma one), several with and without remarks, a Summary, a Corrected, one from Alaska (AKST) and one from San Juan (AST). Check the UTC times, including a local date that's the next day in UTC. An unknown zone is rejected; a truncated bulletin gives its complete reports and doesn't panic.
- **Both feeds agree:** the Enigma report from IEM's JSON and from the bulletin are equal in every shared field, and merge to one.
- **Timeline:** repeats keep the last issued; a report appears at its event time and leaves after its stay; a late one shows in older frames; Winter stays 12 hours.
- **Feed** (fake HTTP client): an IEM error and an IEM timeout both use the NWS in the same poll; IEM is retried after 10 minutes, not sooner; known bulletins aren't fetched again; distant offices aren't fetched; no polling in the background or while switched off; a replay never asks the NWS.
- **Widgets:** `R` and the menu, saved groups, the tap order, a sheet with two reports, the tooltip.

**Verification.**
- Replay Hurricane Ian at KTBW: 2022-09-28 15:00Z to 24:00Z has 115 reports nationwide, 33 from Tampa Bay. Many are of type "Hurricane" or "Tropical Storm", so switch Other on.
- Live, on a day with severe weather: compare the reports around one radar with IEM's own map. Then block `mesonet.agron.iastate.edu` and check the same reports come from the NWS.
- Run the web build against both feeds.

## Web: links to a radar and product, and a Back button that works

**Goal.** On app.darxen.org, the address names what's on screen (`/KTLX/N0Q`), so it can be copied, bookmarked and reloaded. Back and Forward move within the app: Back from About returns to the radar, and Forward opens About again.

**What's wrong today** (checked on app.darxen.org, 2026-12-23).
- The address never changes, because `MaterialApp(home: …)` has one unnamed page after another.
- Without a `Router`, Flutter's web engine keeps one history entry of its own on top of the page's (`SingleEntryBrowserHistory`) and catches Back there. It adds that entry at launch, before any click.
- **Firefox 161:** the Back button skips entries added without a click (`browser.navigation.requireUserInteraction`), so Back on About left for the previous website. Forward then opened the app at its start, not at About.
- **Chromium:** Back closed About, but there's nothing to go forward to, and the next Back left the app.
- **The fix, tested in both browsers on a small page:** add a history entry only in answer to a click or key. Back and Forward then stepped through every entry.

**Addresses.**

| Address | Shows |
|---|---|
| `/` | the remembered radar, else the national map |
| `/KTLX` | that radar, at the remembered product if it has it, else the default |
| `/KTLX/N0Q` | that radar and product |
| `/about`, `/about/licenses` | those pages |

- Upper or lower case both work; the app writes upper case.
- **The product is always the standard name, never the HD one:** `N0Q` even while HD draws `N0B`. The address then doesn't change when HD falls back, and whether to spend the data stays the viewer's choice. A typed `/KTLX/N0B` opens `N0Q` and leaves the HD switch alone.
- An unknown radar shows the national map with "There's no radar called KXYZ". A product the radar doesn't offer opens its default. In both cases the address is corrected in place.
- The page title follows, for tabs, bookmarks and the history menu: `KTLX Reflectivity 0.5° · Darxen`, `About · Darxen`.

**When history gets an entry.**

| Change | History |
|---|---|
| The user picks another radar | new entry |
| About, licenses | new entry |
| A sheet or dialog opens (storm, warning, notice, chooser) | new entry, same address |
| Product or tilt | replaces the current entry: stepping through tilts would bury everything else |
| Anything the app does by itself: opening the remembered radar at `/`, switching to a nearer radar, correcting an address | replaces the current entry |

**Sheets and dialogs.** On a phone, Back should close a sheet, not leave the radar.
- Opening one adds an entry whose state marks it as a sheet. Back closes it.
- Closing it any other way leaves that entry on top, so mark it spent. The next new entry replaces it instead of stacking on it. If Back is pressed first, step past it to the entry below at once, so no press seems to do nothing. Don't call `history.back()` when a sheet closes: it's asynchronous and races with whatever opens next.
- Forward onto a sheet's entry shows the radar without the sheet.
- Popup menus get no entry. Back closes an open menu and then does what it would have done.

**Links and remembered choices.** Opening someone's link shouldn't change your own setup.
- When the address names a radar other than the remembered one, don't save it to `AppPrefs`, and don't switch away or suggest a nearer radar. Both start again once the user picks a radar themselves. HD and Smooth are never changed by a link.
- When it names the remembered radar, start as now. This is what a reload does, since the address always has the radar in it; a radar that location chose keeps following the user.

**App.**
- **Path addresses:** call `usePathUrlStrategy()` (`flutter_web_plugins`), or the addresses would be `/#/KTLX/N0Q`. It needs a conditional import, like `browser_frame_store.dart`.
- **`app/lib/src/app_location.dart`:** an immutable `AppLocation` (radar and product, page) with `parse(Uri)` and `toUri()`. Plain Dart, no widgets.
- **`MaterialApp.router`** on every platform, with a `RouteInformationParser` and a `RouterDelegate` whose `Navigator` has the radar as its first page and About and licenses as pages above it. Using it makes the engine keep real entries (`MultiEntriesBrowserHistory`).
  - **Choosing new or replaced:** left alone, `PlatformRouteInformationProvider` adds an entry when the address differs and replaces when it's equal. That's wrong here for products and for sheets, so report each change through `Router.navigate` or `Router.neglect`.
  - `UpdateNotices` (`MaterialApp.builder`) has to keep working.
  - `showLicensePage` and the About menu item go through the delegate.
- **`RadarSourceController`** stays the one source of what's shown. The delegate listens to it to write the address, and calls `selectSite` or the product switch when the address changes. Write the address when a switch is asked for, not when its first frame arrives, and guard against the two calling each other in a loop.
- **`StartupController.start`** takes the opening location. It also needs a way back to the national map, for Back to `/`.
- **Copy link**, in the app menu on every platform: copies `https://app.darxen.org/KTLX/N0Q` and shows "Link copied". The desktop and Android apps have no address bar to copy from.
- Desktop and Android behave as before, including Android's predictive back. Opening links in the Android app isn't part of this.

**Hosting.**
- Cloudflare Pages already answers any path with the app, since the build has no `404.html`: `/KTBW/N0B` returned it with status 200. Don't add a `404.html`.
- `web/cloudflare/dev_server.mjs` answers 404 for such paths. Serve `index.html` for a path without a file extension.
- A new tab on a deep address must still be cross-origin isolated; `/*` in `_headers` covers it.
- **Privacy:** app.darxen.org uses Cloudflare Web Analytics, which counts page views by address, and may count each address change too. Those will now name radars and products. Check what it records, and say so in the privacy policy (`web/site/public/privacy.html` and `docs/store/privacy-policy.md`) if it does.

**Tests.**
- `AppLocation`: round trips, lower case, HD names, junk, extra path parts.
- With a fake route information provider: which changes add and which replace, from the table above; Back through radar A, radar B, About; Forward again; Back to the national map.
- Sheets: Back closes; closed by a tap, the entry is reused by the next page, and skipped by Back.
- A link to another radar leaves the preferences untouched and stops the location switch, until the user picks one. A link to the remembered radar starts as now.
- The existing startup, About and Android back tests still pass.

**Verification.** In both Firefox and Chromium, with the browser's own Back button: `history.back()` from a script isn't subject to the skipping, so it would have passed with today's bug. Starting from another website:
1. Open the app, pick two radars, open About, then the licenses. Back should step through each one, then leave; Forward should return through them.
2. Open a storm's sheet, press Back, and check the radar stays.
3. Paste a link in a private window, and reload it.

## Web: links to a past time

**Goal.** A link can carry a time: `https://app.darxen.org/KTLX/N0Q?t=2026-12-23T20:36Z` opens that radar at that scan, with the loop leading up to it. It works minutes or years later. Needs "Web: links to a radar and product" above.

**Source.** The AWS bucket HD already reads (`unidata-nexrad-level3`), for every product. It allows browser requests, gets scans within a minute, and names files by time (`TBW_N0C_2026_12_22_18_01_59`). tgftp keeps only its newest 251 files per product, so a link to it would soon break.

Checked at Tampa for 2026-12-22 18Z, one hour each:
- **There:** `N0B`, `N1B`, `N2B`, `NBB`, `N0G`, `N1G`, `N2U`, `N0S`, `N0C`, `N0X`, `N0K`, `N0H`, `NCR`, `EET`, `DVL`, `NVL`, `DPR`, `DAA`, `DTA`, `DU3`, `NST`, `NMD`. For the Tampa TDWR: `TZ0`, `TZL`, `TV0`.
- **Not there: `N0Q` and `N0U`.** Standard 0.5° reflectivity and velocity are only on tgftp now. `N0Q` was in the bucket on 2021-06-01 and gone by 2022-09-28, when `N0B` was there.
- **Also no files:** `TR0`. `NHI` and `NTV` had none either, which may only mean no hail or TVS that hour.

So where a product has an HD twin (`catalog.rs`), a past view asks for the HD file first and then the standard one, whatever the HD switch says. The HD chip shows on and disabled: "Past scans come in HD".

**The time.** UTC, to the minute, `YYYY-MM-DDTHH:MMZ`. It's the scan's own time, and the newest scan starting before the end of that minute is the one shown. A malformed or future time is dropped and the live view opens.

**Getting a time into the address.**
- Paused on a scan other than the newest, the address gains `?t=`. Back on the newest, it loses it.
- Write it by replacing the entry, once the frame has been still for half a second. Never while playing: Safari refuses more than 100 address changes in 30 seconds.
- **Copy link** offers both "Copy link to this radar" (live) and "Copy link to this scan" (with the time). The second is there on the newest scan too, since the address bar can't tell the two apart.

**The past view.**
- **Frames:** the last scans up to the time, as many as the loop length asks for, opened stopped on the linked scan. `AwsRing` already lists "the two hours before now", so give it the linked time as now, plus 15 minutes because a file is named for when it was sent, a little after its scan started. Drop scans that start after the linked minute. Hourly and daily products need a longer reach than two hours.
- **No polling:** list once, download, stop. Changing product or tilt keeps the time.
- **A banner** over the map: "Tue 22 Dec, 18:01 UTC" in the overlay's time zone, and a **Go live** button, which opens the same radar and product live as a new history entry. A past picture must never pass for a live one: no "Next update" line, and scan ages in the overlay are replaced by the date.
- **The clock:** stop the app's clock at the linked time (`setAppClock` with `simulatedClock`, speed 0), as an archive replay does. Warnings then show as they stood, from IEM (`WarningFeed(iemOnly: true)`), and the storm markers come from the bucket. Storm reports too, once that item is in.
- **Left out in the past view:** radar outage notices, location switching, HD fallback, and the 3D view (disabled, "Not available for past scans").
- **Nothing found:** "No scans from KTLX near 22 Dec 18:01 UTC", with Go live. Don't show a scan from another hour instead.

**App.**
- `app/lib/main.dart` builds the feeds and layers once. Move them into a session object made from an optional past time, and rebuild it, with the radar under it, when the address moves between live and past. The clock is set before a session's feeds start.
- `HdRing` (`app/rust/src/api/web_live.rs`) refuses products that aren't HD: allow any with a bucket name.
- `WebLiveWatch` gets a past mode: a fixed now, a single listing, the source order above.
- **Keep past frames out of the live cache.** `BrowserFrameStore` and the in-memory store keep frames by source, and showing old frames as current is already a known issue. Give past sources their own prefix and drop them when the session ends.
- Web only. The desktop and Android apps can copy such a link but not open one; "archive viewing in the app" in Planning covers that, and should reuse this session object and source.

**Tests.**
- `AppLocation` with times: round trip, malformed, future.
- Past listings from recorded S3 pages: the right hours are asked for, including across midnight; the linked scan is chosen; later ones are dropped; the HD twin, then the standard file.
- The address: gains and loses `t` as the loop is paused and returned to the newest; unchanged while playing.
- A past session never polls, never calls the NWS warning feed, and leaves nothing in the live cache. Go live restores the real clock, and Back returns to the past view.

**Verification.**
- Hurricane Ian: `/KTBW/N0Q?t=2022-09-28T19:21Z` shows the 19:21:40Z scan, with that afternoon's warnings.
- Copy a link to a scan 30 minutes old and open it in another browser: the same picture.
- `/TTPA/TZL?t=2026-12-22T18:01Z` for a TDWR, and a date before 2020 for the "no scans" message.

# Planning

## Known issues

Misc:
 * loading darxen.org for the first time shows a confusing blank screen before the map loads
 * `tools/screenshots.py --views android` leaves its test program on the phone in place of Darxen (they share `org.darxen.darxen`). Opened later, it replays one screenshot test and stays on the splash image for good, which looks like a broken app. It should uninstall it when done, or say so, or better use its own application ID (e.g. a `.profile` suffix for profile builds), so that it and `tools/perf.sh --android` sit beside the app from Play instead of replacing it.
 * site names (and other map labels) can render under the product selector toolbar when they're near the top of the map view. Treat the toolbar (and the other overlay corners) as keep-out regions in label placement, or inset the label area.
 * internet connectivity dropping during a fetch can result in much older cached data being displayed, even when newer data is available.  when connectivity returns, reflectivity and velocity lose time synchronization when switching between them.
 * a tapped mesocyclone can show nothing useful: seen at KEVX (2026-12-14 21:39Z), a sheet titled "Mesocyclone" whose one line is also just "Mesocyclone".
   - **Cause.** The 141 MD product labels a circulation with its ID only when its strength rank is at least 5: the RPG's display filter (ICD: "Minimum Display Filter Strength Rank", default 5). At 21:45Z, the 6 labelled circulations were exactly the ones ranked 5–7; the 5 ranked 4 had no label. `md_circulations` (`crates/darxen_core/src/storms.rs`) only takes an ID from the text right after a feature, and `md_rows` joins a circulation to its table row by that ID. So a weak circulation loses its rank and storm: it lands in the nearest cell if there's one, and otherwise becomes a "lone" mesocyclone that `mesoFact` (`app/lib/widgets/storm_details.dart`) can't describe. The table itself lists **every** circulation, with its `AZRAN` and `STM ID`.
   - **What the table offers.** The MD table names a storm (`STM ID`) for every circulation, ranked 4 and below included, and gives each one's `AZRAN`. Checked on two KEVX volumes (21:45Z and 21:51Z) by placing each row at its `AZRAN`: every drawn circulation had a row at its position. So the table is enough to link every circulation to its storm and its facts, with or without a label.
   - **Fix.**
     - **Link by position.** Match each unlabelled circulation to the table row at its position: the row's `AZRAN` against the feature's position, within a km or so. Then put it in the storm the row names, as labelled ones already are, so a storm with only weak circulations still says it has one.
     - **Show the row's facts:** strength rank (and `L` for a low core), low-level rotational velocity and ΔV, base and depth (kft), max rotational velocity and its height, TVS flag, motion and MSI.
     - **Show strength on the map.** Darxen draws every mesocyclone in `kStormMesoYellow` (`app/lib/widgets/storm_painter.dart`), only thicker for type 9, so a rank-4 circulation and a rank-9 one look alike. The strength rank is the algorithm's own measure of how strong a circulation is, and rank 5 is where the RPG starts labelling them. A colour step by rank (e.g. one colour below 5, another for 5 and up, a third for the strongest) would show which ones matter at a glance. Check the colours against the storm overlay's others (hail, TVS) and the reflectivity under them.
     - **Show elevated weak ones differently.** A rank < 5 circulation whose base is above the lowest elevation (no `<` on `BASE`, e.g. circulation 714 at 21:51Z: rank 4, base 9 kft) is the least likely to matter near the ground. A lighter symbol, e.g. a broken ring, would keep it from looking like the ones that do.
   - **If a circulation still has nothing to say,** don't make it tappable on its own. The circle sits right next to, or over, the storm cell's attributes and takes the tap instead.

## Performance

Measured on 2026-12-21, before any optimisation, and again on 2026-12-23 after the fixes since (line meshes, the startup path, the connection lock, map levels on demand, memory, map layers as they arrive: see `ROADMAPPED.md`). The numbers below are the first ones unless they say otherwise. `docs/performance.md` has them all and how to measure (`tools/perf.sh`, `DARXEN_PROFILE`). Re-run the scenarios before and after each change and compare with `tools/perf_compare.py`.

 * **The radar waits behind the outage notices at startup.** `SiteStatusFeed.start` asks for the nationwide notice listing (`DS.75ftm/`) first thing, and `HttpsRemote` sends one request at a time to tgftp, so the radar's own first request waits for it. On a Pixel 6 it took 1.2 s of a 1.6 s cold start. On a warm start it hung until its 15 s timeout, and the newest scan came 17 s late, behind cached frames. The same can happen on returning to the app (`setForeground` fetches the notices too), and to a desktop with HD off.
   - **Several requests at once.** The server's notice (https://tgftp.nws.noaa.gov/readme.txt, written for FTP) allows 20 sessions per customer and asks clients not to open many, list constantly or poll faster than the data changes. Allow up to 8 over HTTPS, so one slow request holds up only its own source. Polling stays as it is: the same requests, not queued behind each other.
   - **A connection kept for the newest scan.** Loop backfill may use only some of them, so a listing or a newest scan never waits for older ones. FTP, the fallback, stays at one session, where the priorities decide who goes first.
   - **Radar first.** With a known site, start its listing and newest scan at once, and the notices after the radar's first answer (or after a few seconds without one, or with no site).
   - **Don't shorten the timeouts.** On a poor connection a short one gives up on requests that would have finished, and starts them again. Darxen should get there in the end, however slow the link.
   - **One slow request isn't an outage.** Today a single HTTPS timeout sends everything to FTP for 5 minutes. When other requests succeeded meanwhile, use FTP for that one only.
 * **3D echo tops draw at a phone's full resolution.** `Storm3DVolumePainter` marches one ray per logical pixel and scales up; `Storm3DPainter` (echo tops, the default) has no such step, so a Pixel 6 marches about 7× as many rays (2.6× density). Frames with echo tops take 40 ms to raster, ~22 a second, against 9 ms without them. Do the same there. Column edges are sharp, unlike the cloud's, so check how they look; an in-between scale may be needed.
 * **Panning drops frames on a phone.** At 90 Hz a frame has 11 ms, and on a Pixel 6 about one pan frame in six takes longer to build, most 11–20 ms, the first ones up to 36. In a CPU profile the largest part of ours is rebuilding line meshes as the view enters new grid cells (`ProjectedOverlay.meshFor`, 22 %), then the radar sites' labels (`SitePainter`, 9 %). Build meshes a little beyond the view and ahead of need, one layer per frame, and keep label placement while only the position changes.
 * **Each loop step rebuilds the whole view.** On a Pixel 6 most steps take 15–28 ms on the UI thread (3 ms on the desktop), so one or two 90 Hz frames are missed. No single cause: the info blocks are measured and laid out again (`infoBlockWidth`, `BottomBlocksLayout`), and the frame's annotation, its product and the active warnings are each asked of Rust again. Keep those per frame, as a loop shows the same ones over and over.
 * **Storm scenes are parsed again on every toggle.** `StormLayer` stops its four watches when hidden and starts new ones when shown; each reports its files separately, and each report changes every volume's file list (`_signatures`), so ~12 volumes are parsed up to four times: 48 parses for one "storms on" with nothing new, 96–190 in a scenario run. Parse a volume once its files stop changing (e.g. after all four watches have reported once), or keep the signatures (and the watches, for a while) across a hide.
 * **The web pays 15–30× the Rust work per bridge call.** A frame decode costs 120–150 ms at the Dart end for 5–9 ms of Rust (the result crosses from the worker, copied), and the map 1.2 s (`asset_load` up to 1.1 s, `city_layer` 1.2 s). Look at how results cross (transferable buffers rather than copies), and at what the city layer does that is slow on the web.
 * **The web downloads its map uncompressed.** app.darxen.org sends the shapefiles as they are (`application/octet-stream` and `application/vnd.dbf`, with no `content-encoding`), where `main.dart.js` comes as Brotli: 18.2 MB for the whole map. gzip makes that 10.2 MB, and the cities' `.dbf` 0.3 MB instead of 2.3. Get Cloudflare to compress them (a content type it compresses, set in `web/cloudflare/_headers`), or ship them compressed, or in a smaller format.
 * **Level II downloads are slow on the UI isolate.** Turning 3D on downloads a 3.6 MB volume with Dart's `http`. On Linux it takes 3.3–4.4 s where `curl` takes 0.6–1.2 s: the socket is read ~4 KB at a time, ~220 reads a second, whether or not frames are being drawn (the event loop only turns ~450 times a second). Fetch it in Rust (as the Level III frames are), or in an isolate.
 * **The 3D view is just at the 60 Hz limit.** After the line meshes it rasters at 15–17 ms a frame (33 before), rotating or not, on a GTX 1080. Slower GPUs will miss it.
 * **Check whether the app can get stuck redrawing.** Under the integration test binding the app draws ~60 frames a second while idle (`perf_scenarios_test.dart`, `idle`; ~30 when each took 32 ms), with no ticker running; launched on its own it idles at 1 frame a second. Find what asks for frames there (a listenable that notifies every frame, a post-frame callback that schedules another), and whether the app ever gets into the same state, e.g. after a pan or a loop. On a Pixel 6 it didn't: after both, the app used 12 ms of UI thread a second.

## New features

TODO:
 * recent radar status messages, not just the newest: when a site's notices come in a cluster, show the earlier ones too. Seen at KTBW on 2026-12-14, when three messages came within 3 hours. The first said the radar was down and techs were working on it. The second said the cause was found and parts were ordered, with a wrong date. The third corrected that date: parts expected Dec 15 around 1400Z. The app showed only the correction. `DS.75ftm/SI.<site>/` keeps a ring of older messages: 157 at KTBW, back to 2019. Show the ones from the current cluster, e.g. messages within a day or so of the newest, newest first, below the status line or in its detail view. Their date headers come in mixed formats (`Message Date:  Dec 14 2026 13:53:05`, `MESSAGE DATE:  AUG 4 2020 12:33:00`).
 * archive viewing in the app: replaying past events is only a developer feature today (`--dart-define=DARXEN_ARCHIVE=…`, `darxen-archive fetch`). Give it a UI: an event browser (title, date, radars, a thumbnail from `docs/screenshots`), opening one replays it as live with the clock and speed controls, and a way back to live data. Bring back a label saying that what's shown is an archive, which was hidden on 2026-12-05 so store screenshots look like live data: it was the info box's last line, `Archive · Hurricane Ian landfall` (`archiveTag` in `app/lib/src/replay.dart`, removed with it). A browser could show it as a banner or chip instead. Events would need to be downloaded on demand (or a few bundled) rather than fetched by hand.
 * unbounded frame history: database-backed archive beyond the 60-frame cache and the server's 251-slot ring, so long loops are possible (e.g. render a multi-day hurricane passage). Thin out or skip trivial clear-air / empty scans. Probably needs a historical source (NCEI / AWS Level III archive) for backfill. GUI: scale the loop window and scrub back to earlier storms.
 * favourite radar sites: star sites in the radar chooser, with a Favourites section above Recent, and favourites shown with a star on their map pips
 * cursor readout (status bar): azimuth/range from the radar, value under the cursor (`RadarRaster::value_of`), beam height, lat/lon
 * settings screen with persisted preferences (overlay `AnnotationConfig`, map layers, default site/product), replacing the temporary dart-define and keyboard toggles
 * hide context-redundant labels (a settings toggle, maybe on by default in the live app): drop the date line under the scan time when that date is today in the shown time zone, and the frame position (`12/12` in `loopLabel`, `app/lib/widgets/radar_loop.dart`, and `compactLoopLabel` in `radar_info_overlay.dart`) when it adds nothing, e.g. stopped on the newest frame of an untrimmed loop. The app's clock and loop controls already say these things, so repeating them is clutter. Renders (`darxen-render` PNGs and GIFs, the in-app export) keep them: once a picture is saved or shared, no UI and no "now" is around it, so the date and frame position are part of what it records. Decide it in the app (it knows today's date), not in `darxen_core::annotation`, which stays clock-free.
 * in-app animation export: write the trimmed loop range to GIF from the GUI (save dialog, or the share sheet on mobile), reusing `darxen_render::animation` through the bridge
 * (maybe) volume-only loop toggle: hide SAILS supplemental cuts for an evenly spaced loop (key, toolbar control, CLI `--no-sails`), with the frame count meaning visible frames. Decide after trying the SAILS labels.
 * precipitation and derived radial products, what's left after the "High-resolution echo tops and VIL" and "Precipitation" specs:
   - DHR 32 (`32dhr`), digital hybrid scan reflectivity: the reflectivity the precipitation estimates are computed from. A candidate for the reflectivity family or the Precipitation group.
   - HHC 177 (`177hh`), hybrid hydrometeor classification: the classes the precipitation estimates use, on the same hybrid scan.
   - Skip:
     - OHA 169 (`169oh`): a 16-level copy of DAA's one-hour total.
     - 197 (`197rr`, AWIPS `NRR`): "Hybrid Scan Rain Rate Class" (SCN 24-11), which rain-rate relationship each bin used. It's a diagnostic of the estimates, not weather. Our ICD copies (Build 19/20) list 197 as reserved, so its class codes aren't documented. The KRTX sample of 2026-12-19 06:31Z had only 0, 30, 40, 70 and 90, with 30/40 near the radar, 70 out to about 200 km and 90 in a ring.
     - The legacy precipitation products, which stopped on 2026-10-06: DSP 138 (`138dp`) and OHP/THP/STP 78–80 (KRTX's newest files are 2026-10-06 20:19), and DPA 81 (volume date 2026-10-06). DOD 174 and DSD 175, which compare dual-pol against those, were last updated 2026-10-14 to 10-29 at the six sites checked.
 * melting layer overlay (166 ML, `166m0`…`166mb`, sub-0.5° `166mx`–`z` at four sites): contour packets `0x0802` (colour) and `0x0E03` (linked contour vectors), four contours per tilt (the melting layer's bottom and top, at the beam centre and edges). Draw them as rings over the matching tilt of any product: they show where the beam crosses the bright band, which explains odd CC/ZDR/HCA rings.
 * VAD wind profile (48 VWP, `48vwp`): packets 10 (axes), 8 (labels) and 4 (wind barbs) form a time-height chart of wind barbs, not a map. Show it as a side panel or popup per site, drawn from decoded barbs (height, direction, speed, RMS) rather than the packet's own layout.
 * the remaining products on tgftp, for completeness; low priority:
   - 113 CFC clutter filter control (`113f*`, 16-level radial, a technical product);
   - 82 SPD supplemental precipitation data, 62 SS storm structure and 74 RCM radar coded message (stand-alone tabular/alphanumeric, which our block parser doesn't read yet);
   - 152 RSL Archive III status (generic packet 28).
   - Skip: `00hml` (hydrologic XML, not radar), `00nnn`, `00rr2` (no radar sites), `00nll` (product 65, stale since 2023) and super-res `00n*b/g` (stale on tgftp; HD reads them from the AWS bucket).
 * watch boxes (tornado and severe thunderstorm watches) and other zone/county-based alerts: the NWS API gives these with `geometry: null` and a list of `affectedZones`/`geocode.SAME` county codes, so they need county shapes keyed by FIPS. Today `counties.shp` is written without its `.dbf`, so keep the GEOID in the map prep. Draw the watch counties with a fill (red for tornado, blue for severe), below the warning polygons. Builds on the warning polygons spec.
 * warning notifications: alert the user when a warning (tornado first; severe and flash flood opt-in) is issued for, or updated to cover, their location or a saved place. Decide it on the device, so no location leaves the phone: the worker fetches the national active warnings (`/alerts/active?event=Tornado%20Warning,…`, filtered by event type to keep it small, with no `point=` or `area=`) and tests the location against the polygons with the warning layer's own point-in-polygon. Android needs a periodic background worker for this; the web can only notify while a tab is open (Notifications API), unless we add a push service. Respect battery: poll only when the user opted in, and back off when there's no convective weather nearby. Don't replace official alerting: say so in the settings text, since Wireless Emergency Alerts and NOAA Weather Radio already do this. Android Auto: check whether the Car App Library's notification rules allow a heads-up for a tornado warning at the car's location. Depends on warning polygons, the location service and the settings screen.
 * precise location: ask for `ACCESS_FINE_LOCATION` alongside `ACCESS_COARSE_LOCATION`, so Android 12+'s prompt offers "Precise" or "Approximate" and the user picks. Approximate fixes can be off by a few kilometres, which makes the location dot's error circle large, and matters more for warning notifications. Keep working with an approximate-only grant. Geolocator's `LocationAccuracy` follows the grant; on the web the browser decides. No policy or data-safety change, since location stays on the device either way, but the policy's permission list already says "precise or approximate".
 * support for displaying multiple products within a single viewport (side by side and quad layouts)
 * support for compositing multiple radar frames from nearby sites (including a nationwide collage view)
 * **Map beyond the US: Canada, Mexico and the Caribbean, plus lakes and water.** The base map is US-only today: Census states and counties, and NWS AWIPS cities, highways and rivers (`tools/prepare-map-assets.sh`). Past the border, echoes sit on a blank background, with no coastline, roads or place names. That's why the Play listing leaves out Canada and Mexico, even though Toronto, Montreal, Ottawa, Windsor, Vancouver, Tijuana, Mexicali, Juárez and the Rio Grande cities are all within range of a US radar.
   - **Layers:**
     - Canadian provinces and Mexican states;
     - country borders and coastlines;
     - outlines of the Caribbean islands: Hispaniola (Haiti and the Dominican Republic), the Bahamas, Turks and Caicos, Cuba, the Virgin Islands and the Lesser Antilles, around the San Juan radar and the Florida radars;
     - lakes: the Great Lakes, and large inland lakes such as Okeechobee, Pontchartrain and the Great Salt Lake. Today only their shores where they're state lines show up;
     - Canadian and Mexican cities and major roads.
   - **Source:** Natural Earth (public domain) at 1:10m for the borders, coastlines, lakes and populated places, and possibly its roads layer. Check its detail against the Census 500k files where they meet at the border, and clip the Natural Earth layers to outside the US so the two don't double up. Credit it in `THIRD-PARTY.md`.
   - **Water colour:** a slightly different colour for oceans and lakes. The map draws only lines today (`LineSegments`, `lines.wgsl`), so this needs filled polygons: triangulated in `darxen_mapprep` (e.g. with `earcutr`) and drawn under the radar. Either:
     - fill land on an ocean-coloured background (the app's background becomes the ocean colour, and land polygons are drawn over it); or
     - fill water polygons (oceans and lakes) on today's background.

     Filling land is less geometry offshore, but the US land needs to come from a polygon layer too. Keep the contrast low, so echoes stay the most visible thing, and match `darxen-render`'s `DEFAULT_BACKGROUND`.
   - **Search:** the radar chooser searches US cities and ZIP codes only; add the Canadian and Mexican cities.
   - **Then list in Play:** add Canada and Mexico (and the Bahamas) to the countries once this ships.
 * Android Auto: weather radar on the car display, safely and compliantly. Android Auto only lets third-party apps use approved categories and templates (the Car App Library), with a limited set of interactions and no custom drawing while the car is moving. So find out whether a radar map qualifies (e.g. under the weather or navigation/POI categories, or with a map template, or as a parked-only experience), and design within the driver-distraction rules: glanceable, auto-updating, no fiddly controls, nothing animated that demands attention. Depends on the Android build.
 * **Play Store release path.** Publish the phone app to production. Android Auto follows on testing tracks, then production once it passes the car review. This replaces the old "darxen android app build" line: the Android build exists and runs on phones and the DHU. Steps, in order:
   1. **Play Console setup.**
      - **Account type.** It's a personal account from 2012. The rule that needs 12 testers for 14 days in a closed test only applies to personal accounts created after 13 Nov 2023, so production access isn't gated. A closed test is still worth running.
      - **The app.** Create it as a new app, `org.darxen.darxen`. The package name is permanent once uploaded.
        - The 2012 app, `me.kevinwells.darxen` (last versionCode 11, version 0.4.2, signing key still held), isn't on the store any more: its listing returns 404.
        - Publishing the rewrite as an update to it would keep its history and reviews, but would also keep the personal package name forever and mean importing the 2012 key into Play App Signing (PEPK export).
        - Recommended (not yet confirmed): a new listing under the darxen.org name. Keep the old key safe; it's only needed if the old listing is ever touched again.
      - **Signing.** Enroll in Play App Signing, with the upload key from the release-build spec.
   2. **Release build.** Done (ROADMAPPED: "Android release build"): `phone` and `auto` flavours, versionCodes `N*10` / `N*10+1`, upload-key signing from `android/key.properties`. Left for release day: create the upload key and `key.properties` (app/README.md "Release builds").
      - **Target SDK.** It already targets API 36, which is required for new apps from 31 Aug 2026.
      - **16 KB pages.** The 64-bit native libs are 16 KB-aligned; the 32-bit `armeabi-v7a` `libdarxen_bridge.so` is 4 KB, which Play allows (its 16 KB rule is for 64-bit code).
   3. **Must-haves before testers.**
      - The About screen and license notices: done (ROADMAPPED: "About screen and open-source license notices"). Checked on the phone and the web.
      - Frame-load errors with copyable details: done (ROADMAPPED: "Frame-load errors: a short message, with details to copy"). Checked on the phone in airplane mode.
      - Back gesture and screen edges: done (ROADMAPPED: "Back gesture and screen edges (targetSdk 36)"). Checked on the phone (3-button and gesture navigation, both landscapes) and on the emulator (360×640 dp at the largest font; a tablet size, both orientations).
      - The "My location" button, so testers who said no to location can opt back in: done (ROADMAPPED: "\"My location\" map button: opt back in to location"). Checked on the emulator and on the phone with real location.
   4. **Policy forms.**
      - **Privacy policy URL** (required for every app): `https://darxen.org/privacy`. The "darxen.org: a static site with the privacy policy" spec in Ready to implement covers it. The draft text is `docs/store/privacy-policy.md`. Play's User Data policy wants the policy to name the entity shown as the developer on the store listing. Once the Play Console developer name is set (it can be "Darxen" rather than a personal name), add a line such as "Darxen is published on Google Play by <that name>."
      - **Data safety:** "no data collected or shared", because location isn't sent off the device, precise or not. Warning notifications keep this true: they're checked on the device.
        - Google Play's own crash and ANR reports (Android vitals) don't need declaring.
        - Adding a crash-reporting SDK (Crashlytics, Sentry and the like) would mean declaring "crash logs" and "diagnostics" as collected, and updating the policy.
        - Cloudflare Web Analytics on the websites doesn't affect the app's form.
      - **Content rating:** the IARC questionnaire (no objectionable content).
      - **Target audience:** 13+, not designed for children.
      - **Ads:** none.
      - **App access:** no login.
      - **Government source:** Play's misrepresentation policy wants apps showing government information to name the source and say they aren't affiliated with it, in the store description. Reuse the THIRD-PARTY.md wording: "Data from the National Weather Service (weather.gov). Darxen is not affiliated with or endorsed by NOAA or the NWS."
   5. **Store listing.** The text is in the repo, in `fastlane/metadata/android/en-US/`, so it's reviewed like code and can be uploaded with `fastlane supply` later.
      - **Drafts:** `title.txt`, `short_description.txt`, `full_description.txt`, and `changelogs/10.txt` (phone) and `11.txt` (auto) for the first versionCodes.
      - **Set in Play Console:** contact email, website (`https://darxen.org`) and the privacy URL; `fastlane supply` doesn't carry these.
      - **Screenshots:** they show archived storms without the archive tag, so the description says so ("Screenshots show real past storms…") to keep them from looking like live conditions.
      - **Text:** title (30 chars), short description (80), full description (4000).
      - **Category:** Weather.
      - **Countries:** chosen on 2026-12-10: the United States (with Alaska and Hawaii), Puerto Rico, the U.S. Virgin Islands, the British Virgin Islands, Guam, the Dominican Republic, Haiti, and Turks and Caicos. Play goes by the account's country, not the phone's location, so each territory has to be listed. The Northern Mariana Islands isn't offered in Play's list. Listing worldwide in 2012 brought "doesn't work in my country" reviews. Canada, Mexico and the Bahamas wait for the map item ("Map beyond the US").
      - **Contact:** email and website.
      - **Graphics:** the icon and feature graphic come from the "App icon and Play art" spec in Ready to implement (into `fastlane/metadata/android/en-US/images/`). Play wants a 512×512 icon, a 1024×500 feature graphic, 2–8 phone screenshots (≥1080 px on the short side, so the listing can be featured), and 7" and 10" tablet screenshots.
   6. **Tracks.**
      - **Internal testing.** Both flavours in one release: phone (versionCode 10) and auto (11). Testers get the auto build, since it has the higher versionCode. Internal testing is the quickest way to get Darxen into a real car (Known issues). Android Auto has no dedicated track: the auto bundle goes on the normal (mobile) internal testing track, and adding the Android Auto form factor (step 7) asks for an Android Auto bundle on a testing track. Don't add "Android Automotive OS": that's Android built into cars, needs `android.hardware.type.automotive`, and its dedicated-track choice is permanent.
      - **Closed testing.** The *phone* flavour, run for the 14 days if the account needs it.
      - **Open testing (the public beta).** The *phone* flavour only.
        - Open testing has a blocking car review, so the auto flavour can't go there until it passes. Internal testers keep getting auto (versionCode 11).
        - Anyone can join from the store listing ("Join the beta"), and new builds reach them before production.
        - It needs the full store listing, the policy forms and a Play review, the same as production.
        - Set a tester limit if wanted (at least 1,000), and turn on private feedback, which arrives through the Console.
        - Before opening it: the specs in Ready to implement (step 3).
        - Each release goes internal → open testing → production, promoting the same build each time.
      - **Production.** The *phone* flavour, starting with a staged rollout. Before switching, read the pre-launch report: Play's automatic crawl on real devices, with crashes, ANRs and accessibility findings.
   7. **Android Auto.**
      - **Opt in:** Play Console → Advanced settings → Form factors → Add form factor → Android Auto.
      - **Review rules by track:** the car quality review doesn't apply on internal testing, is non-blocking on closed testing, and blocks open testing and production.
      - **Weather category:** Android Authority reported in Dec 2024 that the weather category was a beta limited to testing tracks. Google's weather-app page no longer says so; check what the Console says when opting in.
      - **Production:** once the car app passes review and production is open to weather apps, ship the auto flavour to production and retire the phone flavour.
      - **Before submitting:** check against the car app quality guidelines (developer.android.com/docs/quality-guidelines/car-app-quality): driver distraction, and no `NAVIGATION_TEMPLATES` alongside `MAP_TEMPLATES`.
   8. **Later.** A CI release job: tag → both AABs → Gradle Play Publisher or `fastlane supply` to the internal track, with a Play service-account key stored as a GitHub secret.
 * **National mosaic (desktop first, maybe web).**
   - **Source:** NOAA's MRMS, which radar.weather.gov also draws from. Use `ReflectivityAtLowestAltitude` or `MergedBaseReflectivityQC`.
   - **Format:** GRIB2 (PNG-packed, template 5.41), 7000×3500 cells at 0.01° over 20–55°N, 130–60°W. About 1.4 MB gzipped, every 2 minutes. It includes Canadian radars.
   - **Coverage:** separate ALASKA, HAWAII, CARIB and GUAM grids.
   - **Where to get it:**
     - live from `mrms.ncep.noaa.gov/2D/…`, which sends no CORS header, so the web app goes through the proxy;
     - from AWS `noaa-mrms-pds`, which sends CORS `*` and has an archive back to October 2020.
   - **Older replays:** Iowa State's N0Q composite (0.005° PNG, 7.3 MB a frame, since 2010) covers archive replays before 2020, such as Moore 2013.
   - **Projection:** resample in Rust into the view's azimuthal equidistant grid, centred on the site or on the national map's centre. Use `RadarProjection::unproject` per cell, then the N0B 8-bit levels, then `radar.frag`'s grid mode. About 2 km cells nationally and 1 km near a site, so textures stay under 4096 px. Resample only when the centre or the zoom's cell size changes.
   - **Not for the phone:** 1.4 MB a frame is too much for a radar-picking preview on the phone, where the site's own data costs less. Decide per platform; desktop is the first fit.
   - **Regional alternative:** combine 4–8 nearby sites from Level III, which needs no new source. It goes with the multi-site compositing idea.
   - **Privacy policy:** name the new host when this ships.
 * **Desktop distribution, later.** After the first desktop release (0.1.1, Linux and Windows):
   - **macOS:** needs an Apple Developer account ($99/year). Velopack signs and notarizes the `.pkg` and the app (`--signAppIdentity`, `--notaryProfile`). Without notarization, Gatekeeper blocks the app. Build on GitHub's macOS runners; `render-art.py` already writes the macOS icons.
   - **Windows signing:** Azure Artifact Signing ($9.99/month, takes individuals in the US; check sign-up is open) removes the SmartScreen warning. `vpk pack --azureTrustedSignFile` signs the installer and the app.
   - **Microsoft Store:** free for individual developers. The Store signs and updates the app itself, so a Store build would turn off Darxen's own updater (`UpdatePolicy.none`).
   - **Linux packages:**
     - AUR, a `darxen-bin` package that repackages the AppImage's contents;
     - Flathub, which expects an open-source app to build from source, offline: vendored crates and a pinned Flutter SDK (see flatpak-flutter / flutpak).

     Both update through the distro's tools, so turn the updater off there too.
 * **Art assets, second pass (with the artist).** The first pass is the "App icon and Play art" spec in Ready to implement: the 2014 Darxen radar disc redrawn as adaptive layers, the 2014 mirrored-"NEXRAD" banner as the feature graphic, SVG masters in `art/`, and `tools/render-art.py` writing every platform's files (the map is in `art/README.md`). The artist edits or replaces the masters and re-runs the script; nothing else in the tree changes.

   What to ask the artist for:
   1. **The icon masters:** `art/icon/foreground.svg`, `monochrome.svg` and `small.svg`, keeping the 108-unit canvas and the 66-unit safe circle. Options range from a cleaner version of the 2014 disc (vector echoes instead of the 2014 raster, a smoother sweep) to a new mark. It must still read at 48 dp, Android Auto's launcher size, and as the 16 px `small.svg`.
   2. **Feature graphic:** `art/feature-graphic/feature-graphic.svg`, 1024×500. The 2014 banner's raster is upscaled about 3.4× and looks soft; a `darxen-render` crop of a real storm (Ian's eye, Mayfield's hook) can be rendered at any size. Keep the main content away from the edges, with no device frames.
   3. **Wordmark or logo:** "Darxen" in a chosen typeface, alone and beside the icon, as outlined SVG. Reused in the feature graphic, the README header, darxen.org and the social images. The mirrored "NEXRAD" is the 2014 one.
   4. **Notification icon:** a white-on-transparent 24 dp silhouette, because Android draws notification icons as a tinted mask. It's for warning notifications, so not needed yet. Usually the monochrome icon, simplified further.
   5. **Social preview images:** about 1200×630 (`og:image` for darxen.org) and 1280×640 (GitHub's social preview). Same recipe as the feature graphic.
   6. **Brand colour or palette:** `#101418` today, used for the web manifest, the adaptive icon background and the launch screen.

   Also left from the first pass: a Linux hicolor icon and `.desktop` file, with Linux packaging.

   **Not needed:**
   - Android Auto uses the launcher icon, and its action-strip buttons are built-in vector icons (`ic_car_*`).
   - Map and storm symbols are drawn in code.

   **Screenshots.**
   - Store phone and tablet screenshots come from the Android app, made by `tools/screenshots.py --views android` (ROADMAPPED: "Store screenshots from the Android app") into `docs/screenshots/play/`.
   - The desktop `-app.png` and `darxen-render` pictures stay for the README and darxen.org.
   - Car (DHU) screenshots aren't part of a Play listing for Android Auto; only Automotive OS asks for them. Take them by hand with the DHU's `screenshot` command, for the README and darxen.org.

   The unbounded frame history item can reuse the `ArchiveSource` for backfill.
 * darxen.org homepage: what Darxen is, screenshots, download links (Play Store, desktop builds), and the source link. Reuse the art assets.
 * time-scaled playback for composite views (multiple sites, or several products from one site): a `FrameTiming` implementation where each frame's duration is proportional to the real gap between scans, with long gaps (outages, cadence changes) condensed to a frame or two. Single-site, single-product views stay on `UniformTiming`. Do this alongside compositing.
 * more animation export formats behind the `AnimationEncoder` trait: APNG (full colour), WebP, MP4 (via ffmpeg, for multi-day loops)
 * city names and radar site pips in CLI (`darxen-render`) output, reusing the app's label placement (sites before cities) and the bundled font from the metadata overlay
