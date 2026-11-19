use std::{borrow::Cow, io::Write};

use chrono::{TimeZone, Utc};
use darxen_core::radar::{
    self,
    compression::{self, Compression},
    header::nexrad_datetime,
    pdb::OperationalMode,
    symbology::{self, unpack_rle, RadialEncoding, PACKET_DIGITAL_RADIAL, PACKET_RADIAL_RLE},
    wmo, ParseError, PAYLOAD_OFFSET,
};

// ---------------------------------------------------------------------------
// Synthetic message builders
// ---------------------------------------------------------------------------

const PRODUCT_CODE: i16 = 94;
const DATE_2022_09_18: u16 = 19_254;
const TIME_18_48_52: u32 = 67_732;

struct Bytes(Vec<u8>);

impl Bytes {
    fn new() -> Self {
        Self(Vec::new())
    }
    fn u8(mut self, v: u8) -> Self {
        self.0.push(v);
        self
    }
    fn u16(mut self, v: u16) -> Self {
        self.0.extend_from_slice(&v.to_be_bytes());
        self
    }
    fn i16(mut self, v: i16) -> Self {
        self.0.extend_from_slice(&v.to_be_bytes());
        self
    }
    fn u32(mut self, v: u32) -> Self {
        self.0.extend_from_slice(&v.to_be_bytes());
        self
    }
    fn i32(mut self, v: i32) -> Self {
        self.0.extend_from_slice(&v.to_be_bytes());
        self
    }
    fn raw(mut self, v: &[u8]) -> Self {
        self.0.extend_from_slice(v);
        self
    }
}

/// Message Header + PDB + `payload`.
fn message(hw51: u16, uncompressed_size: u32, payload: &[u8]) -> Vec<u8> {
    let symbology_offset = if payload.is_empty() { 0 } else { 60 };
    let mut b = Bytes::new()
        // Message Header (HW1–9)
        .i16(PRODUCT_CODE)
        .u16(DATE_2022_09_18)
        .u32(TIME_18_48_52)
        .u32((PAYLOAD_OFFSET + payload.len()) as u32)
        .u16(552)
        .u16(0)
        .u16(3)
        // PDB (HW10–60)
        .u16(0xFFFF)
        .i32(27_705)
        .i32(-82_402)
        .i16(122)
        .i16(PRODUCT_CODE)
        .i16(2)
        .i16(212)
        .i16(1428)
        .u16(48)
        .u16(DATE_2022_09_18)
        .u32(TIME_18_48_52 - 20)
        .u16(DATE_2022_09_18)
        .u32(TIME_18_48_52 - 1)
        .u16(0)
        .u16(0)
        .u16(1)
        .u16(5);
    for t in [0xFEC0, 5, 254, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0] {
        b = b.u16(t);
    }
    b = b
        .u16(0)
        .u16(0)
        .u16(0)
        .u16(53)
        .u16(hw51)
        .u16((uncompressed_size >> 16) as u16)
        .u16(uncompressed_size as u16)
        .u8(0)
        .u8(0)
        .u32(symbology_offset)
        .u32(0)
        .u32(0);
    assert_eq!(b.0.len(), PAYLOAD_OFFSET, "builder must emit exactly 120 header bytes");
    b.raw(payload).0
}

fn symbology_block(layers: &[Vec<u8>]) -> Vec<u8> {
    let body_len: usize = layers.iter().map(|l| 6 + l.len()).sum();
    let mut b = Bytes::new()
        .u16(0xFFFF)
        .u16(1)
        .u32((10 + body_len) as u32)
        .u16(layers.len() as u16);
    for layer in layers {
        b = b.u16(0xFFFF).u32(layer.len() as u32).raw(layer);
    }
    b.0
}

/// `radials`: (start ×10, delta ×10, RLE bytes; must be an even count).
fn rle_packet(first_bin: u16, bins: u16, radials: &[(u16, u16, &[u8])]) -> Vec<u8> {
    let mut b = Bytes::new()
        .u16(PACKET_RADIAL_RLE)
        .u16(first_bin)
        .u16(bins)
        .i16(0)
        .i16(0)
        .u16(1000)
        .u16(radials.len() as u16);
    for &(start, delta, rle) in radials {
        assert_eq!(rle.len() % 2, 0);
        b = b.u16((rle.len() / 2) as u16).u16(start).u16(delta).raw(rle);
    }
    b.0
}

/// `radials`: (start ×10, delta ×10, data bytes). Odd counts get a pad byte.
fn digital_packet(bins: u16, radials: &[(u16, u16, &[u8])]) -> Vec<u8> {
    let mut b = Bytes::new()
        .u16(PACKET_DIGITAL_RADIAL)
        .u16(0)
        .u16(bins)
        .i16(0)
        .i16(0)
        .u16(999)
        .u16(radials.len() as u16);
    for &(start, delta, data) in radials {
        b = b.u16(data.len() as u16).u16(start).u16(delta).raw(data);
        if data.len() % 2 == 1 {
            b = b.u8(0xEE); // pad byte that must never be read as data
        }
    }
    b.0
}

fn bzip2(data: &[u8]) -> Vec<u8> {
    let mut enc = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::best());
    enc.write_all(data).unwrap();
    enc.finish().unwrap()
}

fn with_wmo(message: &[u8]) -> Vec<u8> {
    let mut file = b"SDUS62 KTBW 181848\r\r\nN0QTBW\r\r\n".to_vec();
    file.extend_from_slice(message);
    file
}

fn fixture(name: &str) -> Vec<u8> {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&path).unwrap_or_else(|e| panic!("reading {path}: {e}"))
}

// ---------------------------------------------------------------------------
// Header parsing
// ---------------------------------------------------------------------------

#[test]
fn message_header_and_pdb_fields() {
    let msg = message(0, 0, &[]);
    let (header, pdb) = radar::parse_headers(&msg).unwrap();

    assert_eq!(header.message_code, PRODUCT_CODE);
    assert_eq!(header.date, DATE_2022_09_18);
    assert_eq!(header.time, TIME_18_48_52);
    assert_eq!(header.length, 120);
    assert_eq!(header.source_id, 552);
    assert_eq!(header.block_count, 3);

    assert_eq!(pdb.product_code, PRODUCT_CODE);
    assert!((pdb.latitude_deg() - 27.705).abs() < 1e-9);
    assert!((pdb.longitude_deg() + 82.402).abs() < 1e-9);
    assert_eq!(pdb.height_ft, 122);
    assert_eq!(pdb.operational_mode(), OperationalMode::Precipitation);
    assert_eq!(pdb.vcp, 212);
    assert_eq!(pdb.volume_scan_number, 48);
    assert_eq!(pdb.elevation_number, 1);
    assert_eq!(pdb.p3, 5);
    assert_eq!(pdb.thresholds[0] as i16, -320);
    assert_eq!(pdb.thresholds[2], 254);
    assert_eq!(pdb.p7, 53);
    assert_eq!(pdb.compression_method_raw(), 0);
    assert_eq!(pdb.symbology_offset, 0);
}

#[test]
fn timestamps_use_day_one_equals_1970_01_01() {
    assert_eq!(
        nexrad_datetime(1, 0),
        Some(Utc.with_ymd_and_hms(1970, 1, 1, 0, 0, 0).unwrap())
    );
    assert_eq!(nexrad_datetime(0, 0), None);

    let (header, pdb) = radar::parse_headers(&message(0, 0, &[])).unwrap();
    let expected = Utc.with_ymd_and_hms(2022, 9, 18, 18, 48, 52).unwrap();
    assert_eq!(header.timestamp(), Some(expected));
    assert_eq!(pdb.generation_timestamp(), Some(expected - chrono::Duration::seconds(1)));
    assert_eq!(pdb.volume_scan_timestamp(), Some(expected - chrono::Duration::seconds(20)));
}

#[test]
fn operational_mode_preserves_unknown_values() {
    assert_eq!(OperationalMode::from(0), OperationalMode::Maintenance);
    assert_eq!(OperationalMode::from(1), OperationalMode::CleanAir);
    assert_eq!(OperationalMode::from(7), OperationalMode::Unknown(7));
}

#[test]
fn pdb_without_divider_is_rejected() {
    let mut msg = message(0, 0, &[]);
    msg[18] = 0x00;
    assert!(matches!(radar::parse_headers(&msg), Err(ParseError::Header(_))));
}

#[test]
fn truncated_prefix_is_rejected() {
    let msg = message(0, 0, &[]);
    assert!(matches!(
        radar::parse_headers(&msg[..100]),
        Err(ParseError::Truncated { needed: 120, available: 100, .. })
    ));
}

// ---------------------------------------------------------------------------
// WMO / NOAAPort framing
// ---------------------------------------------------------------------------

#[test]
fn scanner_skips_wmo_and_awips_lines() {
    let file = with_wmo(&message(0, 0, &[]));
    assert_eq!(wmo::find_message_start(&file).unwrap(), 30);

    let wmo = wmo::frame(&file).unwrap().wmo_header().unwrap();
    assert_eq!(wmo.ttaaii, "SDUS62");
    assert_eq!(wmo.cccc, "KTBW");
    assert_eq!(wmo.yygggg, "181848");
    assert_eq!(wmo.bbb, None);
    assert_eq!(wmo.awips_id.as_deref(), Some("N0QTBW"));
}

#[test]
fn scanner_skips_noaaport_sequence_line_and_reads_bbb() {
    let mut file = b"\x01\r\r\n123 \r\r\nSDUS62 KTBW 181848 CCA\r\r\nN0QTBW\r\r\n".to_vec();
    let start = file.len();
    file.extend_from_slice(&message(0, 0, &[]));

    assert_eq!(wmo::find_message_start(&file).unwrap(), start);
    let wmo = wmo::frame(&file).unwrap().wmo_header().unwrap();
    assert_eq!(wmo.ttaaii, "SDUS62");
    assert_eq!(wmo.bbb.as_deref(), Some("CCA"));
    assert_eq!(wmo.awips_id.as_deref(), Some("N0QTBW"));
}

#[test]
fn scanner_accepts_bare_message() {
    let msg = message(0, 0, &[]);
    let framed = wmo::frame(&msg).unwrap();
    assert_eq!(framed.preamble.len(), 0);
    assert_eq!(framed.message.len(), msg.len());
    assert_eq!(framed.wmo_header(), None);
}

#[test]
fn scanner_rejects_non_nexrad_input() {
    let junk = vec![0x41u8; 400];
    assert!(matches!(
        wmo::find_message_start(&junk),
        Err(ParseError::NoMessageHeader { .. })
    ));
    assert!(matches!(
        wmo::find_message_start(b"short"),
        Err(ParseError::NoMessageHeader { .. })
    ));
}

// ---------------------------------------------------------------------------
// Decompression detection
// ---------------------------------------------------------------------------

#[test]
fn uncompressed_payload_is_borrowed_without_copy() {
    let sym = symbology_block(&[rle_packet(0, 4, &[(0, 10, &[0x41, 0x00])])]);
    let msg = message(0, 0, &sym);

    assert_eq!(compression::detect(&msg).unwrap(), Compression::None);
    match compression::materialize_payload(&msg).unwrap() {
        Cow::Borrowed(b) => assert!(std::ptr::eq(b, msg.as_slice())),
        Cow::Owned(_) => panic!("uncompressed payload must not be copied"),
    }
}

#[test]
fn bzip2_payload_is_spliced_behind_header() {
    let sym = symbology_block(&[rle_packet(0, 4, &[(0, 10, &[0x41, 0x00])])]);
    let msg = message(1, sym.len() as u32, &bzip2(&sym));

    assert_eq!(compression::detect(&msg).unwrap(), Compression::Bzip2);
    let logical = compression::materialize_payload(&msg).unwrap();
    assert!(matches!(logical, Cow::Owned(_)));
    assert_eq!(&logical[..PAYLOAD_OFFSET], &msg[..PAYLOAD_OFFSET]);
    assert_eq!(&logical[PAYLOAD_OFFSET..], sym.as_slice());
}

#[test]
fn bzip2_signature_wins_when_hw51_is_reused() {
    let sym = symbology_block(&[]);
    let msg = message(7, 0, &bzip2(&sym));
    assert_eq!(compression::detect(&msg).unwrap(), Compression::Bzip2);
}

#[test]
fn hw51_flag_on_uncompressed_divider_is_tolerated() {
    let msg = message(1, 0, &symbology_block(&[]));
    assert_eq!(compression::detect(&msg).unwrap(), Compression::None);
}

#[test]
fn hw51_flag_without_signature_is_an_error() {
    let msg = message(1, 0, &[0x12, 0x34, 0x56, 0x78]);
    assert!(matches!(
        compression::detect(&msg),
        Err(ParseError::CompressionMismatch)
    ));
}

#[test]
fn corrupt_bzip2_stream_is_an_error() {
    let mut payload = bzip2(&symbology_block(&[]));
    let n = payload.len();
    payload[n / 2..].fill(0);
    let msg = message(1, 0, &payload);
    assert!(matches!(compression::materialize_payload(&msg), Err(ParseError::Bzip2(_))));
}

#[test]
fn detection_requires_hw51() {
    assert!(matches!(
        compression::detect(&[0u8; 50]),
        Err(ParseError::Truncated { offset: 100, .. })
    ));
}

// ---------------------------------------------------------------------------
// Radial extraction
// ---------------------------------------------------------------------------

#[test]
fn rle_nibbles_expand_into_runs() {
    // 0x32 = run 3 of level 2, 0x15 = run 1 of level 5; bins past the runs untouched.
    let mut out = [0u8; 6];
    unpack_rle(&[0x32, 0x15], &mut out);
    assert_eq!(out, [2, 2, 2, 5, 0, 0]);
}

#[test]
fn rle_runs_past_bin_count_are_clipped() {
    let mut out = [0u8; 4];
    unpack_rle(&[0xF7, 0x23], &mut out);
    assert_eq!(out, [7, 7, 7, 7]);
}

#[test]
fn rle_packet_end_to_end_through_bzip2() {
    let packet = rle_packet(
        2,
        6,
        &[
            (0, 10, &[0x31, 0x2F]),   // 0.0°: [1,1,1,15,15,0]
            (3595, 10, &[0x64, 0x00]), // 359.5°: [4;6]
        ],
    );
    let sym = symbology_block(&[packet]);
    let file = with_wmo(&message(1, sym.len() as u32, &bzip2(&sym)));

    let product = radar::parse(&file).unwrap();
    assert_eq!(product.compression, Compression::Bzip2);
    assert_eq!(product.wmo.unwrap().awips_id.as_deref(), Some("N0QTBW"));

    let symbology = product.symbology.unwrap();
    assert_eq!(symbology.layer_count, 1);
    assert!(symbology.skipped_packets.is_empty());
    let data = &symbology.radials[0];
    assert_eq!(data.encoding, RadialEncoding::Rle16Level);
    assert_eq!(data.encoding.packet_code(), 0xAF1F);
    assert_eq!(data.first_bin, 2);
    assert_eq!(data.bin_count, 6);
    assert!((data.scale_factor() - 1.0).abs() < 1e-6);
    assert_eq!(data.radial_count(), 2);
    assert_eq!(data.start_angles_deg, vec![0.0, 359.5]);
    assert_eq!(data.delta_angles_deg, vec![1.0, 1.0]);
    assert_eq!(data.radial(0).unwrap().bins, &[1, 1, 1, 15, 15, 0]);
    assert_eq!(data.radial(1).unwrap().bins, &[4, 4, 4, 4, 4, 4]);
    assert_eq!(data.radial(2), None);
    assert_eq!(data.levels.len(), 12);
}

#[test]
fn digital_packet_honours_halfword_padding() {
    let packet = digital_packet(3, &[(5, 5, &[10, 200, 255]), (10, 5, &[0, 1, 2])]);
    let sym = symbology_block(&[packet]);
    let product = radar::parse(&message(0, 0, &sym)).unwrap();

    let data = &product.symbology.unwrap().radials[0];
    assert_eq!(data.encoding, RadialEncoding::Digital256Level);
    assert_eq!(data.encoding.packet_code(), 16);
    let radials: Vec<_> = data.radials().collect();
    assert_eq!(radials.len(), 2);
    assert_eq!(radials[0].bins, &[10, 200, 255]);
    assert_eq!(radials[1].bins, &[0, 1, 2]); // pad byte 0xEE never leaks in
    assert!((radials[1].start_angle_deg - 1.0).abs() < 1e-6);
    assert!((radials[1].delta_angle_deg - 0.5).abs() < 1e-6);
}

#[test]
fn digital_radial_shorter_than_bin_count_is_zero_filled() {
    let packet = digital_packet(4, &[(0, 10, &[9, 8])]);
    let logical = message(0, 0, &symbology_block(&[packet]));
    let sym = symbology::decode(&logical, 60).unwrap();
    assert_eq!(sym.radials[0].levels, vec![9, 8, 0, 0]);
}

#[test]
fn unknown_packet_skips_only_its_layer() {
    let unknown_layer = Bytes::new().u16(0x0001).u16(4).raw(&[0, 0, 0, 0]).0;
    let radial_layer = rle_packet(0, 2, &[(0, 10, &[0x23, 0x00])]);
    let sym = symbology_block(&[unknown_layer, radial_layer]);
    let product = radar::parse(&message(0, 0, &sym)).unwrap();

    let symbology = product.symbology.unwrap();
    assert_eq!(symbology.layer_count, 2);
    assert_eq!(symbology.skipped_packets.as_slice(), &[0x0001]);
    assert_eq!(symbology.radials.len(), 1);
    assert_eq!(symbology.radials[0].levels, vec![3, 3]);
}

#[test]
fn truncated_radial_is_an_error_not_a_panic() {
    let mut packet = rle_packet(0, 4, &[(0, 10, &[0x41, 0x00])]);
    packet.truncate(packet.len() - 1);
    let sym = symbology_block(&[packet]);
    assert!(matches!(
        radar::parse(&message(0, 0, &sym)),
        Err(ParseError::Truncated { .. })
    ));
}

#[test]
fn bad_block_id_is_rejected() {
    let mut sym = symbology_block(&[]);
    sym[3] = 2;
    assert!(matches!(
        radar::parse(&message(0, 0, &sym)),
        Err(ParseError::BadBlockId(2))
    ));
}

// ---------------------------------------------------------------------------
// Real products
// ---------------------------------------------------------------------------

#[test]
fn real_p94_digital_reflectivity() {
    let file = fixture("p94r0-sample.sn");
    let product = radar::parse(&file).unwrap();

    let wmo = product.wmo.as_ref().unwrap();
    assert_eq!(
        (wmo.ttaaii.as_str(), wmo.cccc.as_str(), wmo.yygggg.as_str()),
        ("SDUS62", "KTBW", "181848")
    );
    assert_eq!(wmo.awips_id.as_deref(), Some("N0QTBW"));

    assert_eq!(product.header.message_code, 94);
    assert_eq!(
        product.header.timestamp(),
        Some(Utc.with_ymd_and_hms(2022, 9, 18, 18, 48, 52).unwrap())
    );
    assert_eq!(product.header.length as usize, file.len() - 30);

    let pdb = &product.description;
    assert_eq!(pdb.product_code, 94);
    assert!((pdb.latitude_deg() - 27.705).abs() < 1e-9);
    assert!((pdb.longitude_deg() + 82.402).abs() < 1e-9);
    assert_eq!(pdb.operational_mode(), OperationalMode::Precipitation);
    assert_eq!(pdb.compression_method_raw(), 1);
    assert_eq!(product.compression, Compression::Bzip2);

    // ICD: HW52–53 = uncompressed size excluding Message Header and PDB.
    let framed = wmo::frame(&file).unwrap();
    let logical = compression::materialize_payload(framed.message).unwrap();
    assert_eq!(logical.len() - PAYLOAD_OFFSET, pdb.uncompressed_size() as usize);

    let symbology = product.symbology.unwrap();
    let data = &symbology.radials[0];
    assert_eq!(data.encoding, RadialEncoding::Digital256Level);
    assert_eq!(data.radial_count(), 360);
    assert_eq!(data.bin_count, 460);
    assert_eq!(data.levels.len(), 360 * 460);
    assert!(data.start_angles_deg.iter().all(|a| (0.0..360.0).contains(a)));
    assert!(data.delta_angles_deg.iter().all(|d| (0.9..=1.1).contains(d)));
    assert!(data.levels.iter().any(|&l| l > 1), "expected some echoes");
}

#[test]
fn real_tdwr_digital_reflectivity() {
    let file = fixture("tdwr-base-48nmi-sample.last");
    let product = radar::parse(&file).unwrap();

    assert_eq!(product.wmo.as_ref().unwrap().awips_id.as_deref(), Some("TZ0TPA"));
    assert_eq!(product.description.product_code, 180);
    assert_eq!(product.compression, Compression::Bzip2);

    let symbology = product.symbology.unwrap();
    assert!(symbology.skipped_packets.is_empty());
    let data = &symbology.radials[0];
    assert_eq!(data.encoding, RadialEncoding::Digital256Level);
    assert_eq!(data.levels.len(), data.radial_count() * usize::from(data.bin_count));
    assert!(data.radial_count() >= 360);
}

// ---------------------------------------------------------------------------
// Header-only summaries and directory listings
// ---------------------------------------------------------------------------

mod summaries {
    use darxen_core::radar::{self, list_frames, parse_summary, RadarRaster, SUMMARY_READ_BYTES};

    use super::fixture;

    #[test]
    fn summary_matches_the_full_parse() {
        for name in ["p94r0-sample.sn", "tdwr-base-48nmi-sample.last"] {
            let bytes = fixture(name);
            let raster = RadarRaster::from_product(&radar::parse(&bytes).unwrap()).unwrap();
            let summary = parse_summary(&bytes[..SUMMARY_READ_BYTES]).unwrap();
            assert_eq!(summary, parse_summary(&bytes).unwrap(), "{name}: the head is enough");
            assert_eq!(summary.site_id, raster.site_id, "{name}");
            assert_eq!((summary.site_lat, summary.site_lon), (raster.site_lat, raster.site_lon));
            assert_eq!(summary.product_code, raster.metadata.product_code);
            assert_eq!(summary.volume_scan_epoch, raster.metadata.volume_scan_epoch);
        }
    }

    #[test]
    fn summary_fails_cleanly() {
        let bytes = fixture("p94r0-sample.sn");
        assert!(parse_summary(&bytes[..100]).is_err(), "truncated");
        assert!(parse_summary(&[]).is_err());
        assert!(parse_summary(&fixture("states.shp")).is_err(), "not Level III");
    }

    #[test]
    fn listing_keeps_the_most_common_site_and_product() {
        let dir = std::env::temp_dir().join(format!("darxen-list-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("nested")).unwrap();
        let p94 = fixture("p94r0-sample.sn");
        std::fs::write(dir.join("b.sn"), &p94).unwrap();
        std::fs::write(dir.join("a.sn"), &p94).unwrap();
        std::fs::write(dir.join("tdwr.last"), fixture("tdwr-base-48nmi-sample.last")).unwrap();
        std::fs::write(dir.join("notes.txt"), b"not radar").unwrap();
        std::fs::write(dir.join("nested/c.sn"), &p94).unwrap();

        let listing = list_frames(&dir).unwrap();
        let names: Vec<_> = listing.frames.iter().map(|f| f.path.file_name().unwrap().to_str().unwrap()).collect();
        assert_eq!(names, ["a.sn", "b.sn"], "same scan time: ordered by path; subdirectories ignored");
        assert_eq!(listing.skipped, 2, "the TDWR file and the text file");
        assert!(list_frames(&dir.join("missing")).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
