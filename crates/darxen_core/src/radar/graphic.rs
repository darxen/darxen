//! Graphic packets: the symbols, text, vectors and storm detections of the
//! storm-cell products (58 STI, 59 HI, 61 TVS, 141 MD), and the pages of the
//! Graphic Alphanumeric Block.
//!
//! Every packet here carries its length in bytes after the code, so an
//! unknown one is skipped without losing the rest of its layer.
//!
//! In the symbology block, positions are I/J in km/4 from the radar, **I east
//! and J north**; [`GraphicPacket`] holds them in km. In the Graphic
//! Alphanumeric Block they are screen pixels (x right, y down), also ÷ 4.

use std::fmt;

use super::{symbology::Reader, ParseError};

const KM_PER_NMI: f32 = 1.852;

/// A position: km east (`x_km`) and north (`y_km`) of the radar (in the
/// GAB, screen pixels ÷ 4, x right and y down).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Point {
    pub x_km: f32,
    pub y_km: f32,
}

/// Bearing and range of a position from the radar, as the storm tables
/// give them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AzRan {
    /// Degrees clockwise from north.
    pub az_deg: f32,
    pub range_nmi: f32,
}

impl Point {
    pub const fn new(x_km: f32, y_km: f32) -> Point {
        Point { x_km, y_km }
    }

    /// Straight-line distance to `other`.
    pub fn distance_km(self, other: Point) -> f32 {
        (self.x_km - other.x_km).hypot(self.y_km - other.y_km)
    }

    /// Bearing and range from the radar.
    pub fn az_ran(self) -> AzRan {
        AzRan {
            az_deg: self.x_km.atan2(self.y_km).to_degrees().rem_euclid(360.0),
            range_nmi: self.x_km.hypot(self.y_km) / KM_PER_NMI,
        }
    }
}

/// A storm cell's two-character ID: a letter and a digit, `C0`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct StormId(pub [u8; 2]);

impl StormId {
    /// `C0` as a storm ID; `None` unless a capital letter and a digit.
    pub fn parse(token: &str) -> Option<StormId> {
        match token.as_bytes() {
            &[a, b] if a.is_ascii_uppercase() && b.is_ascii_digit() => Some(StormId([a, b])),
            _ => None,
        }
    }
}

impl fmt::Display for StormId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&String::from_utf8_lossy(&self.0))
    }
}

/// One decoded graphic packet.
#[derive(Debug, Clone, PartialEq)]
pub enum GraphicPacket {
    /// Packets 1 and 8: text at a position, with a colour level (8 only).
    Text { at: Point, color: Option<u16>, text: String },
    /// Packet 2: special symbols at a position. STI draws a storm's current
    /// position `"`, its past positions `!` and forecasts `#`; MD its
    /// tracks `$` (past) and `%` (forecast).
    SpecialSymbol { at: Point, symbol: String },
    /// Packets 6 and 9: one line through `points`, with a colour level (9).
    LinkedVector { color: Option<u16>, points: Vec<Point> },
    /// Packets 7 and 10: separate segments, with a colour level (10).
    UnlinkedVector { color: Option<u16>, segments: Vec<(Point, Point)> },
    /// Packets 3 and 11: a mesocyclone (11: 3-D correlated shear) of `radius_km`.
    Mesocyclone { at: Point, radius_km: f32, correlated_shear: bool },
    /// Packets 12 (TVS) and 26 (elevated TVS).
    Tvs { at: Point, elevated: bool },
    /// Packet 15: a storm's two-character ID (`C0`) at its position.
    StormId { at: Point, id: StormId },
    /// Packet 19: a storm's hail probabilities (%) and maximum expected size
    /// (inches, as the packet gives it); `None` beyond the algorithm's range.
    Hail { at: Point, poh: Option<u8>, posh: Option<u8>, max_size_in: Option<u8> },
    /// Packet 20: a point feature. MDA: kind 9 (rank ≥ 5, low base), 10
    /// (rank ≥ 5, elevated) and 11 (rank < 5), attribute = radius in km/4;
    /// legacy mesocyclones 1–4, TVSs 5–8.
    PointFeature { at: Point, kind: u16, attribute: i16 },
    /// Packet 25: an STI circle of `radius_km` (current position).
    StiCircle { at: Point, radius_km: f32 },
    /// Packets 23 (past) and 24 (forecast): one storm's track, as its own
    /// symbols and vectors.
    Track { forecast: bool, packets: Vec<GraphicPacket> },
}

/// Packet codes [`decode_packet`] reads.
pub const GRAPHIC_PACKETS: [u16; 17] = [1, 2, 3, 6, 7, 8, 9, 10, 11, 12, 15, 19, 20, 23, 24, 25, 26];

/// Codes with a length field this module skips: wind barbs (4), vector
/// arrows (5), hail positive/probable (13, 14), cell trends (21, 22).
const SKIPPABLE: [u16; 6] = [4, 5, 13, 14, 21, 22];

/// −999: "beyond the maximum range for algorithm processing".
const OUT_OF_RANGE: i16 = -999;

/// km per I/J unit.
const KM_PER_UNIT: f32 = 0.25;

/// What decoding one packet gave.
pub(crate) enum Decoded {
    Packet(GraphicPacket),
    /// A known packet kind this module does not keep (its code).
    Skipped(u16),
}

/// Whether [`decode_packet`] can read (or skip) packet `code`.
pub(crate) fn handles(code: u16) -> bool {
    GRAPHIC_PACKETS.contains(&code) || SKIPPABLE.contains(&code)
}

/// Decodes packet `code` (one of [`handles`]); `r` is positioned just after
/// the code. Packets that repeat their entries (12, 15, 19, 20, 25, 26)
/// give one [`GraphicPacket`] per entry.
pub(crate) fn decode_packet(code: u16, r: &mut Reader<'_>, out: &mut Vec<Decoded>) -> Result<(), ParseError> {
    let length = usize::from(r.u16()?);
    let mut body = r.sub(length)?;
    let b = &mut body;
    let packet = match code {
        // Text: (value), I, J, characters.
        1 | 8 => {
            let color = if code == 8 { Some(b.u16()?) } else { None };
            let at = point(b)?;
            let text = text(b.rest());
            GraphicPacket::Text { at, color, text }
        }
        2 => {
            let at = point(b)?;
            GraphicPacket::SpecialSymbol { at, symbol: text(b.rest()) }
        }
        6 | 9 => {
            let color = if code == 9 { Some(b.u16()?) } else { None };
            let mut points = Vec::new();
            while !b.is_empty() {
                points.push(point(b)?);
            }
            GraphicPacket::LinkedVector { color, points }
        }
        7 | 10 => {
            let color = if code == 10 { Some(b.u16()?) } else { None };
            let mut segments = Vec::new();
            while !b.is_empty() {
                segments.push((point(b)?, point(b)?));
            }
            GraphicPacket::UnlinkedVector { color, segments }
        }
        23 | 24 => {
            let mut packets = Vec::new();
            while !b.is_empty() {
                let inner = b.u16()?;
                if !handles(inner) {
                    return Err(ParseError::UnknownPacket { code: inner, offset: b.offset() });
                }
                let mut decoded = Vec::new();
                decode_packet(inner, b, &mut decoded)?;
                packets.extend(decoded.into_iter().filter_map(|d| match d {
                    Decoded::Packet(p) => Some(p),
                    Decoded::Skipped(_) => None,
                }));
            }
            GraphicPacket::Track { forecast: code == 24, packets }
        }
        code if SKIPPABLE.contains(&code) => {
            out.push(Decoded::Skipped(code));
            return Ok(());
        }
        // Repeated entries.
        _ => {
            while !b.is_empty() {
                let at = point(b)?;
                out.push(Decoded::Packet(match code {
                    3 | 11 => GraphicPacket::Mesocyclone {
                        at,
                        radius_km: f32::from(b.i16()?) * KM_PER_UNIT,
                        correlated_shear: code == 11,
                    },
                    12 | 26 => GraphicPacket::Tvs { at, elevated: code == 26 },
                    15 => {
                        let id = b.bytes(2)?;
                        GraphicPacket::StormId { at, id: StormId([id[0], id[1]]) }
                    }
                    19 => GraphicPacket::Hail {
                        at,
                        poh: percent(b.i16()?),
                        posh: percent(b.i16()?),
                        max_size_in: percent(b.i16()?),
                    },
                    20 => GraphicPacket::PointFeature { at, kind: b.u16()?, attribute: b.i16()? },
                    25 => GraphicPacket::StiCircle { at, radius_km: f32::from(b.i16()?) * KM_PER_UNIT },
                    // Not reached: `handles` admits no other code.
                    _ => {
                        out.push(Decoded::Skipped(code));
                        return Ok(());
                    }
                }));
            }
            return Ok(());
        }
    };
    out.push(Decoded::Packet(packet));
    Ok(())
}

fn point(r: &mut Reader<'_>) -> Result<Point, ParseError> {
    Ok(Point::new(f32::from(r.i16()?) * KM_PER_UNIT, f32::from(r.i16()?) * KM_PER_UNIT))
}

/// A percentage or size, `None` for −999 (or any other negative).
fn percent(raw: i16) -> Option<u8> {
    if raw == OUT_OF_RANGE || raw < 0 { None } else { Some(raw.min(255) as u8) }
}

/// ASCII text, trailing NULs and blanks trimmed; anything else shown as `?`.
pub(crate) fn text(bytes: &[u8]) -> String {
    let s: String = bytes
        .iter()
        .map(|&b| if (0x20..0x7F).contains(&b) { b as char } else if b == 0 { ' ' } else { '?' })
        .collect();
    s.trim_end().to_owned()
}

/// Decodes a run of graphic packets filling `r` (a layer, a GAB page).
/// Codes this module doesn't know end the run, and are returned with the
/// skipped ones.
pub(crate) fn decode_packets(r: &mut Reader<'_>) -> Result<(Vec<GraphicPacket>, Vec<u16>), ParseError> {
    let mut packets = Vec::new();
    let mut skipped = Vec::new();
    while !r.is_empty() {
        let code = r.u16()?;
        if !handles(code) {
            skipped.push(code);
            break;
        }
        let mut decoded = Vec::new();
        decode_packet(code, r, &mut decoded)?;
        for d in decoded {
            match d {
                Decoded::Packet(p) => packets.push(p),
                Decoded::Skipped(code) => skipped.push(code),
            }
        }
    }
    Ok((packets, skipped))
}
