use chrono::{DateTime, Utc};
use darxen_core::status::{
    parse_ftm, parse_gsm, Availability, Mode, State, StatusError, GSM_BLOCK_LENGTH,
};

const KTBW_FTM: &[u8] = include_bytes!("fixtures/status/DS.75ftm.ktbw");
const TJFK_FTM: &[u8] = include_bytes!("fixtures/status/DS.75ftm.tjfk");
const KDGX_FTM: &[u8] = include_bytes!("fixtures/status/DS.75ftm.kdgx");
/// A blank line before an upper-case `MESSAGE DATE:` line.
const KHDC_FTM: &[u8] = include_bytes!("fixtures/status/DS.75ftm.khdc");
/// KTBW at 2026-11-30 23:00Z, in precipitation mode.
const KTBW_GSM: &[u8] = include_bytes!("fixtures/status/DS.p2gsm.ktbw");

fn at(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
}

#[test]
fn the_ktbw_notice_is_dated_by_its_message_date() {
    let ftm = parse_ftm("ktbw", KTBW_FTM, at("2026-11-05T12:05:00Z")).unwrap();
    assert_eq!(ftm.site, "KTBW");
    assert_eq!(ftm.issued, at("2026-11-05T12:05:16Z"));
    assert!(ftm.dated);
    assert_eq!(ftm.text, "KTBW WILL BE OFFLINE FOR MAINTENANCE UNTIL APPROXIMATELY 1600Z.");
}

#[test]
fn a_tdwr_bulletin_takes_the_listing_time_and_keeps_its_lines() {
    let listed = at("2026-11-30T18:55:00Z");
    let ftm = parse_ftm("TJFK", TJFK_FTM, listed).unwrap();
    assert_eq!(ftm.issued, listed);
    assert!(!ftm.dated);
    assert_eq!(
        ftm.text,
        "TDWR OUTAGE NOTIFICATION\n\
         NATIONAL WEATHER SERVICE NEW YORK NY\n\
         155 PM EST MON NOV 30 2026\n\
         \n\
         THE JOHN F. KENNEDY TERMINAL DOPPLER WEATHER RADAR /TJFK/ IS\n\
         OUT OF SERVICE. A RETURN TO SERVICE IS UNKNOWN AT THIS TIME."
    );
    assert!(ftm.one_line().starts_with("TDWR OUTAGE NOTIFICATION NATIONAL WEATHER SERVICE"));
}

#[test]
fn the_kdgx_maintenance_notice_keeps_its_mixed_case_lines() {
    let ftm = parse_ftm("KDGX", KDGX_FTM, at("2026-11-30T23:05:00Z")).unwrap();
    assert_eq!(ftm.issued, at("2026-11-30T23:05:42Z"));
    assert_eq!(
        ftm.text,
        "The DGX radar will be down for planned maintenance tomorrow, Dec 1st, beginning\n\
         around 830 AM and lasting up to 4 hours."
    );
    assert_eq!(
        ftm.one_line(),
        "The DGX radar will be down for planned maintenance tomorrow, Dec 1st, beginning around 830 AM and lasting up to 4 hours."
    );
}

#[test]
fn an_upper_case_message_date_after_a_blank_line_counts() {
    let ftm = parse_ftm("KHDC", KHDC_FTM, at("2026-12-01T13:56:00Z")).unwrap();
    assert_eq!((ftm.issued, ftm.dated), (at("2026-12-01T13:55:17Z"), true));
    assert_eq!(ftm.text, "KHDC WILL BE DOWN FOR MAINTENANCE THROUGH 1600CST (2200Z) TODAY.");
}

#[test]
fn a_date_far_from_the_listing_time_gives_way_to_it() {
    // Six hours early: local time written as UTC.
    let listed = at("2026-11-05T18:05:00Z");
    let ftm = parse_ftm("KTBW", KTBW_FTM, listed).unwrap();
    assert_eq!((ftm.issued, ftm.dated), (listed, false));
    // In the future of the file: a typo.
    let listed = at("2026-11-04T12:05:00Z");
    assert_eq!(parse_ftm("KTBW", KTBW_FTM, listed).unwrap().issued, listed);
    // Sent half an hour after it was written: its own date.
    let ftm = parse_ftm("KTBW", KTBW_FTM, at("2026-11-05T12:35:00Z")).unwrap();
    assert_eq!(ftm.issued, at("2026-11-05T12:05:16Z"));
}

#[test]
fn noise_lines_and_blank_runs_go() {
    let bytes = b"NOUS64 KJAN 302305\r\r\nFTMDGX\r\r\n\r\r\n*****\r\r\nBACK IN SERVICE   \r\r\n\r\r\n\r\r\n*** AT 1545Z ***\r\r\n$$\r\r\n";
    let ftm = parse_ftm("KDGX", bytes, at("2026-12-01T00:00:00Z")).unwrap();
    assert_eq!(ftm.text, "BACK IN SERVICE\n\n AT 1545Z");
    assert_eq!(parse_ftm("KDGX", b"NOUS64 KJAN 302305\r\r\nFTMDGX\r\r\n$$\r\r\n", at("2026-12-01T00:00:00Z")), Err(StatusError::EmptyText));
}

#[test]
fn the_ktbw_status_decodes() {
    let gsm = parse_gsm(KTBW_GSM).unwrap();
    assert_eq!(gsm.issued, at("2026-11-30T23:00:00Z"));
    assert_eq!(gsm.mode, Mode::Precipitation);
    assert_eq!(gsm.vcp, 215);
    assert_eq!(gsm.elevations_deg.len(), 16);
    assert_eq!(gsm.elevations_deg[..7], [0.5, 0.9, 1.3, 1.8, 2.4, 3.1, 0.5], "a SAILS cut after 3.1°");
    assert_eq!(*gsm.elevations_deg.last().unwrap(), 19.5);
    assert_eq!(gsm.rda_state(), State::Operate);
    assert!(gsm.rda_operability.online());
    assert_eq!(gsm.rda_operability.name(), "online");
    assert_eq!(gsm.rda_alarms, 0, "no alarms");
    assert!(gsm.data_enabled.reflectivity() && gsm.data_enabled.velocity() && gsm.data_enabled.dual_pol());
    assert_eq!(gsm.rpg_state(), State::Operate);
    assert!(gsm.rpg_operability.online());
    assert_eq!(gsm.product_availability(), Availability::Available);
    // HW58 = 0x001b: AVSET, SAILS, RxRN and CBT.
    assert_eq!(gsm.vcp_flags.0, 0x001b);
    assert!(gsm.sails() && gsm.avset());
    assert!(!gsm.vcp_flags.mrle());
    assert_eq!(gsm.rda_build, Some(24.2));
    assert!(!gsm.is_outage());
    assert_eq!(gsm.headline("KTBW"), None, "operate and online say nothing");
    assert_eq!(gsm.summary(), "Precip mode · VCP 215");
}

/// `KTBW_GSM` with halfword `n` (from the Message Header) set to `value`.
fn with_halfword(n: usize, value: u16) -> Vec<u8> {
    let mut bytes = KTBW_GSM.to_vec();
    let at = 30 + 2 * (n - 1); // after the 30-byte WMO heading and AWIPS id
    bytes[at..at + 2].copy_from_slice(&value.to_be_bytes());
    bytes
}

#[test]
fn standby_and_shutdown_make_a_headline() {
    let standby = parse_gsm(&with_halfword(36, 0x0004)).unwrap();
    assert_eq!(standby.rda_state(), State::Standby);
    assert_eq!(standby.headline("ktbw").as_deref(), Some("KTBW radar in standby (status 23:00Z)"));
    let restart = parse_gsm(&with_halfword(36, 0x0008)).unwrap();
    assert_eq!(restart.headline("KTBW").as_deref(), Some("KTBW radar restarting (status 23:00Z)"));
    let inoperable = parse_gsm(&with_halfword(13, 0x0020)).unwrap();
    assert_eq!(inoperable.headline("KTBW").as_deref(), Some("KTBW radar inoperable (status 23:00Z)"));
    let shutdown = parse_gsm(&with_halfword(13, 0x0010)).unwrap();
    assert_eq!(shutdown.rda_operability.name(), "commanded shutdown");
    assert_eq!(shutdown.headline("KTBW").as_deref(), Some("KTBW radar shut down (status 23:00Z)"));
    let unknown = parse_gsm(&with_halfword(36, 0)).unwrap();
    assert_eq!(unknown.rda_state(), State::Indeterminate);
    assert_eq!(unknown.headline("KTBW"), None, "an indeterminate state is not news");
    let clear = parse_gsm(&with_halfword(12, 1)).unwrap();
    assert_eq!(clear.summary(), "Clear air mode · VCP 215");
}

#[test]
fn bad_input_is_an_error_not_a_panic() {
    assert!(matches!(parse_gsm(b""), Err(StatusError::NoGsmHeader { .. })));
    assert!(matches!(parse_gsm(&KTBW_GSM[..40]), Err(StatusError::NoGsmHeader { .. }) | Err(StatusError::Truncated { .. })));
    assert!(matches!(parse_gsm(&KTBW_GSM[..100]), Err(StatusError::Truncated { needed: 200, available: 70 })));
    // Another message code, or another block length.
    assert!(matches!(parse_gsm(&with_halfword(1, 3)), Err(StatusError::NoGsmHeader { .. })));
    assert!(matches!(parse_gsm(&with_halfword(11, GSM_BLOCK_LENGTH + 2)), Err(StatusError::NoGsmHeader { .. })));
    assert!(parse_gsm(KTBW_FTM).is_err());
    // A GSM read as text is not empty, but nothing panics on any prefix.
    for n in 0..KTBW_GSM.len() {
        let _ = parse_gsm(&KTBW_GSM[..n]);
        let _ = parse_ftm("KTBW", &KTBW_FTM[..n.min(KTBW_FTM.len())], at("2026-11-05T12:05:00Z"));
    }
    // Without the WMO heading, the message alone.
    assert_eq!(parse_gsm(&KTBW_GSM[30..]).unwrap().vcp, 215);
}
