import 'dart:typed_data';

import 'package:clock/clock.dart';
import 'package:darxen/src/rust/api/annotation.dart' show FrameCut;
import 'package:darxen/src/rust/api/live.dart';
import 'package:darxen/src/rust/api/sites.dart';
import 'package:darxen/src/site_status.dart';
import 'package:darxen/widgets/radar_source_controller.dart';
import 'package:darxen/widgets/radar_viewport.dart' show SiteTooltip;
import 'package:darxen/widgets/radar_info_overlay.dart'
    show InfoBox, RadarInfoOverlay;
import 'package:darxen/widgets/site_notice.dart'
    show NoticeLine, kNoticeLineMaxWidth;
import 'package:darxen/widgets/site_layer.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'fake_catalog.dart';
import 'radar_info_overlay_test.dart'
    show FakeAnnotator, baseConfig, est, mockFrame;
import 'site_switch_test.dart' show FakeSources;

/// 2026-12-01 18:00Z.
const now = 1796148000;

FreeTextDto ftm(String site, String text, {int ageMin = 120}) => FreeTextDto(
  site: site,
  text: text,
  oneLine: text.replaceAll('\n', ' '),
  issuedEpoch: now - ageMin * 60,
);

GeneralStatusDto gsm({String state = 'operate', String? headline}) =>
    GeneralStatusDto(
      state: state,
      operability: 'online',
      mode: 'precip',
      vcp: 215,
      availability: 'available',
      summary: 'Precip mode · VCP 215',
      issuedEpoch: now - 3600,
      headline: headline,
    );

SiteStatusDto status(
  String site, {
  FreeTextDto? notice,
  GeneralStatusDto? state,
}) => SiteStatusDto(
  site: site,
  ftm: notice,
  gsm: state,
  headline: state?.headline,
);

/// A [SiteStatusApi] without Rust or a network.
class FakeStatusApi implements SiteStatusApi {
  Map<String, int> index = const {};
  final sites = <String, SiteStatusDto>{};
  int indexCalls = 0;
  final asked = <String>[];

  @override
  Future<Map<String, int>> outageIndex() async {
    indexCalls++;
    return index;
  }

  @override
  Future<SiteStatusDto> siteStatus(String site) async {
    asked.add(site);
    return sites[site] ?? status(site);
  }
}

const _offline =
    'KTBW WILL BE OFFLINE FOR MAINTENANCE UNTIL APPROXIMATELY 1600Z.';

void main() {
  group('statusNote', () {
    test('a recent notice joins a quiet radar\'s status line', () {
      final s = status('KTBW', notice: ftm('KTBW', _offline));
      expect(
        statusNote(s, quiet: true, now: now),
        'KTBW: "$_offline" (2 h ago)',
      );
      expect(
        statusNote(s, quiet: false, now: now),
        isNull,
        reason: 'a radar that is scanning needs no note',
      );
    });

    test('an older notice joins a quiet radar\'s line with its date', () {
      final s = status(
        'KTBW',
        notice: ftm('KTBW', _offline, ageMin: 3 * 24 * 60),
      );
      expect(
        statusNote(s, quiet: true, now: now),
        'KTBW last notice, Nov 28: "$_offline"',
      );
      expect(statusNote(s, quiet: false, now: now), isNull);
    });

    test('a radar in standby says so, notice or not', () {
      final standby = gsm(
        state: 'standby',
        headline: 'KTBW radar in standby (status 17:00Z)',
      );
      expect(
        statusNote(status('KTBW', state: standby), quiet: false, now: now),
        'KTBW radar in standby (status 17:00Z)',
      );
      expect(
        statusNote(
          status(
            'KTBW',
            state: standby,
            notice: ftm('KTBW', 'DOWN', ageMin: 5),
          ),
          quiet: true,
          now: now,
        ),
        'KTBW radar in standby (status 17:00Z) · KTBW: "DOWN" (5 min ago)',
      );
      expect(
        statusNote(status('KTBW', state: gsm()), quiet: true, now: now),
        isNull,
        reason: 'operate, online',
      );
    });
  });

  test('ages and dates', () {
    expect(noticeAge(now - 20, now), 'just now');
    expect(noticeAge(now - 12 * 60, now), '12 min ago');
    expect(noticeAge(now - 47 * 3600, now), '47 h ago');
    expect(noticeAge(now - 5 * 86400, now), '5 days ago');
    expect(noticeDate(1793880316), 'Nov 5');
  });

  group('tooltip', () {
    late FakeStatusApi api;
    late SiteStatusFeed feed;
    setUp(() {
      api = FakeStatusApi();
      feed = SiteStatusFeed(api: api);
    });
    tearDown(() => feed.dispose());

    test('mode and VCP, and a recent notice', () async {
      api.sites['KTBW'] = status(
        'KTBW',
        notice: ftm('KTBW', _offline),
        state: gsm(),
      );
      await feed.fetch('KTBW');
      expect(tooltipStatusLines(feed, 'KTBW', quiet: false, now: now), [
        'Precip mode · VCP 215',
        'Notice 2 h ago: KTBW WILL BE OFFLINE FOR MAINTENANCE UNTIL APPROXIMATELY 1600Z.',
      ]);
    });

    test(
      'an old notice only while the radar is quiet, with its date',
      () async {
        api.sites['KTBW'] = status(
          'KTBW',
          notice: ftm('KTBW', 'BACK IN SERVICE', ageMin: 3 * 24 * 60),
        );
        await feed.fetch('KTBW');
        expect(
          tooltipStatusLines(feed, 'KTBW', quiet: false, now: now),
          isEmpty,
        );
        expect(tooltipStatusLines(feed, 'KTBW', quiet: true, now: now), [
          'Last notice, Nov 28: BACK IN SERVICE',
        ]);
      },
    );

    testWidgets('a long notice is whole, wrapped to the tooltip\'s width', (
      tester,
    ) async {
      const tjfk =
          'TDWR OUTAGE NOTIFICATION NATIONAL WEATHER SERVICE NEW YORK NY 155 PM EST MON NOV 30 2026 THE JOHN F. '
          'KENNEDY TERMINAL DOPPLER WEATHER RADAR /TJFK/ IS OUT OF SERVICE. A RETURN TO SERVICE IS UNKNOWN AT THIS TIME.';
      api.sites['TJFK'] = status(
        'TJFK',
        notice: ftm('TJFK', tjfk, ageMin: 36 * 60),
      );
      await tester.runAsync(() => feed.fetch('TJFK'));
      final lines = tooltipStatusLines(feed, 'TJFK', quiet: true, now: now);
      expect(lines, ['Last notice, Nov 30: $tjfk']);
      await tester.pumpWidget(
        Center(
          child: SiteTooltip(
            lines: ['TJFK · New York City JFK, NY · TDWR', ...lines],
          ),
        ),
      );
      final size = tester.getSize(find.byKey(const Key('siteTooltip')));
      expect(size.width, lessThanOrEqualTo(SiteTooltip.maxWidth));
      expect(
        size.height,
        greaterThan(4 * 11.5),
        reason: 'the notice wraps over several lines',
      );
    });

    test('a badged site before its notice has loaded', () async {
      api.index = {'KDGX': now - 3 * 3600};
      await feed.refreshIndex();
      expect(tooltipStatusLines(feed, 'KDGX', quiet: false, now: now), [
        'Notice 3 h ago',
      ]);
      expect(tooltipStatusLines(feed, 'KTBW', quiet: false, now: now), isEmpty);
    });
  });

  group('SiteStatusFeed', () {
    testWidgets(
      'the index at start and every 15 min; the selected site on selection',
      (tester) async {
        final api = FakeStatusApi()
          ..index = {'KDGX': now - 3600, 'KABR': now - 2 * 86400};
        final feed = SiteStatusFeed(api: api);
        addTearDown(feed.dispose);
        var changes = 0;
        feed.addListener(() => changes++);
        await withClock(
          Clock.fixed(DateTime.fromMillisecondsSinceEpoch(now * 1000)),
          () async {
            feed.start();
            await tester.pump();
            expect(api.indexCalls, 1);
            expect(feed.outages.value, {
              'KDGX': now - 3600,
              'KABR': now - 2 * 86400,
            });
            expect(feed.hasRecentNotice('kdgx', now), isTrue);
            expect(
              feed.hasRecentNotice('KABR', now),
              isFalse,
              reason: 'over a day old',
            );
            expect(feed.hasRecentNotice('KTBW', now), isFalse);

            feed.select('ktbw');
            await tester.pump();
            expect(api.asked, ['KTBW']);
            feed.quiet('KTBW'); // within a minute: not again
            await tester.pump();
            expect(api.asked, ['KTBW']);
            expect(feed.quietSite, 'KTBW');
            expect(changes, greaterThanOrEqualTo(3));
          },
        );

        await tester.pump(const Duration(minutes: 15));
        expect(
          (api.indexCalls, api.asked.length),
          (2, 2),
          reason: 'the index and the selected site again',
        );

        feed.setForeground(false);
        expect(feed.polling, isFalse);
        await tester.pump(const Duration(hours: 1));
        expect(api.indexCalls, 2, reason: 'not in the background');
        feed.setForeground(true);
        await tester.pump();
        expect(
          (api.indexCalls, api.asked.length),
          (3, 3),
          reason: 'at once on return',
        );
      },
    );
  });

  group('status line', () {
    late FakeSources fakes;
    late RadarSourceController sources;
    late FakeStatusApi api;
    late SiteStatusFeed feed;

    setUp(() {
      fakes = FakeSources();
      api = FakeStatusApi();
      feed = SiteStatusFeed(api: api);
    });
    tearDown(() {
      sources.dispose();
      feed.dispose();
    });

    Future<void> pumpLine(WidgetTester tester) => tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: Align(
            alignment: Alignment.bottomRight,
            child: SiteStatusScope(
              feed: feed,
              child: SwitchStatusLine(
                controller: sources,
                child: const Text('next update'),
              ),
            ),
          ),
        ),
      ),
    );

    /// Opens KTBW (on the test's clock, which the fresh gate reads) and
    /// shows the status line.
    Future<void> show(WidgetTester tester, List<LiveFrameInfo> frames) async {
      sources = RadarSourceController(
        'live://KTBW/N0Q',
        open: fakes.open,
        uriForSite: FakeSources.uriFor,
        catalog: FakeCatalog(),
      );
      await fakes.send(tester, 'live://KTBW/N0Q', frames);
      await pumpLine(tester);
    }

    /// KTBW's newest scan [ageMin] minutes before [now].
    List<LiveFrameInfo> scansEndingAgo(int ageMin) => [
      for (var i = 0; i < 3; i++)
        LiveFrameInfo(
          path: 'f$i',
          scanTimeEpoch: now - ageMin * 60 - (2 - i) * 300,
          seq: i,
          cut: FrameCut.unknown,
          sailsIndex: 0,
        ),
    ];

    testWidgets(
      'a quiet radar shows its recent notice on one line; a tap opens it',
      (tester) async {
        api.sites['KTBW'] = status('KTBW', notice: ftm('KTBW', _offline));
        await withClock(
          Clock.fixed(DateTime.fromMillisecondsSinceEpoch(now * 1000)),
          () async {
            await show(tester, scansEndingAgo(45));
            await tester.pump(); // the quiet report, then the fetch
            await tester.pump();
            expect(api.asked, ['KTBW']);
            final line = tester.widget<Text>(
              find.descendant(
                of: find.byKey(const Key('statusNotice')),
                matching: find.byType(Text),
              ),
            );
            expect(line.data, 'No recent scans · KTBW: "$_offline" (2 h ago)');
            expect(
              (line.maxLines, line.overflow),
              (1, TextOverflow.ellipsis),
              reason: 'the tap shows the rest',
            );
            expect(
              tester.getSize(find.byKey(const Key('statusNotice'))).width,
              lessThanOrEqualTo(kNoticeLineMaxWidth),
            );
            expect(find.text('next update'), findsOneWidget);

            await tester.tap(find.byKey(const Key('statusNotice')));
            await tester.pumpAndSettle();
            expect(find.byKey(const Key('noticeSheet')), findsOneWidget);
            expect(find.text('KTBW radar notice'), findsOneWidget);
            expect(find.text('Issued Dec 1 16:00Z · 2 h ago'), findsOneWidget);
            final text = tester.widget<SelectableText>(
              find.byType(SelectableText),
            );
            expect(text.data, _offline);
          },
        );
      },
    );

    testWidgets(
      'a scanning radar adds nothing; once quiet, an old notice shows with its date',
      (tester) async {
        api.sites['KTBW'] = status(
          'KTBW',
          notice: ftm('KTBW', _offline, ageMin: 30 * 60),
        );
        await withClock(
          Clock.fixed(DateTime.fromMillisecondsSinceEpoch(now * 1000)),
          () async {
            await show(tester, scansEndingAgo(4));
            await feed.fetch('KTBW');
            await tester.pump();
            expect(find.byKey(const Key('statusNotice')), findsNothing);
            expect(find.textContaining('No recent scans'), findsNothing);
          },
        );
        // An hour on with no new scan: quiet, as the line's own timer finds.
        // The notice is 31 h old by then: dated, not aged, but still there to
        // tap (there is no hover on a phone).
        await withClock(
          Clock.fixed(DateTime.fromMillisecondsSinceEpoch((now + 3600) * 1000)),
          () async {
            await tester.pump(const Duration(seconds: 31));
            expect(
              find.text(
                'No recent scans · KTBW last notice, Nov 30: "$_offline"',
              ),
              findsOneWidget,
            );
            expect(feed.quietSite, 'KTBW');
          },
        );
      },
    );

    testWidgets('a radar in standby says so while scans still show', (
      tester,
    ) async {
      api.sites['KTBW'] = status(
        'KTBW',
        state: gsm(
          state: 'standby',
          headline: 'KTBW radar in standby (status 17:00Z)',
        ),
      );
      await withClock(
        Clock.fixed(DateTime.fromMillisecondsSinceEpoch(now * 1000)),
        () async {
          await show(tester, scansEndingAgo(4));
          await feed.fetch('KTBW');
          await tester.pump();
          expect(
            find.text('KTBW radar in standby (status 17:00Z)'),
            findsOneWidget,
          );
        },
      );
    });

    testWidgets('a failed switch shows the new site\'s notice', (tester) async {
      api.sites['KDGX'] = status(
        'KDGX',
        notice: ftm(
          'KDGX',
          'The DGX radar will be down for planned maintenance',
          ageMin: 90,
        ),
      );
      await withClock(
        Clock.fixed(DateTime.fromMillisecondsSinceEpoch(now * 1000)),
        () async {
          await show(tester, scansEndingAgo(4));
          sources.selectSite('KDGX');
          await fakes.send(
            tester,
            'live://KDGX/N0Q',
            [],
            error: 'no frames available',
            errorKind: LiveErrorKind.noFrames,
            noFrames: true,
          );
          await tester.pump();
          await tester.pump();
          expect(api.asked, contains('KDGX'));
          // The failure and the notice, each opening its own details.
          expect(find.text('No recent scans  Details'), findsOneWidget);
          expect(
            find.text(
              'KDGX: "The DGX radar will be down for planned maintenance" (1 h ago)',
            ),
            findsOneWidget,
          );
        },
      );
    });
  });

  testWidgets(
    'in the info overlay, the notice takes taps; the other boxes pass them to the map',
    (tester) async {
      var mapTaps = 0;
      final notice = status(
        'TJFK',
        notice: ftm(
          'TJFK',
          'THE TJFK TDWR IS OUT OF SERVICE.',
          ageMin: 36 * 60,
        ),
      );
      await tester.pumpWidget(
        MaterialApp(
          home: Scaffold(
            body: SizedBox(
              width: 800,
              height: 600,
              child: Stack(
                fit: StackFit.expand,
                children: [
                  GestureDetector(
                    behavior: HitTestBehavior.opaque,
                    onTap: () => mapTaps++,
                  ),
                  RadarInfoOverlay(
                    frame: mockFrame(scanEpoch: now),
                    config: baseConfig,
                    siteIcao: 'TJFK',
                    annotate: FakeAnnotator().call,
                    localZone: est,
                    bottomRight: NoticeLine(
                      text: 'No recent scans · TJFK last notice, Nov 30: "…"',
                      status: notice,
                    ),
                  ),
                ],
              ),
            ),
          ),
        ),
      );
      await tester.tap(find.byType(InfoBox).first); // the site block, top left
      expect(mapTaps, 1);
      await tester.tap(find.byKey(const Key('statusNotice')));
      await tester.pumpAndSettle();
      expect(mapTaps, 1);
      expect(find.byKey(const Key('noticeSheet')), findsOneWidget);
      expect(
        tester.widget<SelectableText>(find.byType(SelectableText)).data,
        'THE TJFK TDWR IS OUT OF SERVICE.',
      );
    },
  );

  group('badges', () {
    test(
      'sites with a notice in the last day get a "!" on their pip',
      () async {
        final api = FakeStatusApi()
          ..index = {'KDGX': now - 3600, 'KABR': now - 3 * 86400};
        final feed = SiteStatusFeed(api: api);
        addTearDown(feed.dispose);
        await feed.refreshIndex();
        final layer = SiteLayer(
          standardSites,
          _sites,
          Float32List.fromList([0, 0, 50, 0, -50, 0]),
        );
        addTearDown(layer.dispose);
        final canvas = _CircleCanvas();
        withClock(
          Clock.fixed(DateTime.fromMillisecondsSinceEpoch(now * 1000)),
          () {
            SitePainter(
              layer: layer,
              maxRangeKm: 200,
              notices: feed,
            ).paint(canvas, const Size(400, 400));
          },
        );
        final (badge, _) = SitePainter.badgeAt(
          const Offset(250, 200),
          standardSites,
        );
        final amber = canvas.circles
            .where((c) => c.$3 == kNoticeBadgeColor.toARGB32())
            .toList();
        expect(amber.map((c) => c.$1), [
          badge,
        ], reason: 'KDGX only: KABR\'s is old');
      },
    );
  });
}

final _sites = [
  for (final (icao, lon) in [('KTBW', -82.4), ('KDGX', -82.0), ('KABR', -82.8)])
    RadarSiteInfo(
      icao: icao,
      name: icao,
      state: 'FL',
      latDeg: 27.7,
      lonDeg: lon,
      elevationFt: 0,
      network: SiteNetwork.wsr88D,
    ),
];

/// Records circles; every other canvas call is a no-op.
class _CircleCanvas implements Canvas {
  final circles = <(Offset, double, int)>[];

  @override
  void drawCircle(Offset c, double radius, Paint paint) =>
      circles.add((c, radius, paint.color.toARGB32()));

  @override
  dynamic noSuchMethod(Invocation invocation) => null;
}
