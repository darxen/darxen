//! NEXRAD Level II (Archive II) volumes: the reflectivity sweeps, for the 3D
//! view's volume ([`crate::volume`]).
//!
//! An Archive II file is a 24-byte volume header (`AR2V0006.`, the volume's
//! date and time, the site) and then LDM records: a big-endian `i32` length
//! (negative on the volume's last record) and a bzip2 stream. Each record
//! holds messages, each behind a 12-byte channel header and a 16-byte message
//! header (size in halfwords, type, date and time). The first record is the
//! metadata (fixed 2432-byte slots: types 15, 13, 18, 3, 5 and 2); the rest
//! carry Message 31, one radial each, about 120 to a record:
//!
//! * the data header: azimuth, elevation number and angle, and pointers to
//!   the data blocks, relative to the header;
//! * `RVOL`: the site's position and height, and the VCP;
//! * `DREF`: reflectivity, one code per gate, `dBZ = (code − offset) / scale`
//!   for codes 2 and up (0 below the threshold, 1 range folded).
//!
//! Only reflectivity is kept. A volume cut short (the newest, still
//! arriving) decodes up to its last whole record.

use std::io::Read;

use thiserror::Error;

/// Every way decoding a Level II volume can fail.
#[derive(Debug, Error)]
pub enum Level2Error {
    /// No `AR2V` volume header, and the bytes don't start with a record.
    #[error("not an Archive II volume")]
    NotArchive2,
    /// A record's bzip2 stream was corrupt, before any radial was read.
    #[error("bzip2 decompression failed in record {record}: {source}")]
    Bzip2 {
        record: usize,
        #[source]
        source: std::io::Error,
    },
    /// The volume decoded but held no reflectivity.
    #[error("no reflectivity radials in the volume")]
    NoReflectivity,
}

/// Largest decompressed record accepted (a real one is about 1.2 MB).
const MAX_RECORD_BYTES: u64 = 16 << 20;

/// The size of a message slot other than Message 31.
const SLOT_BYTES: usize = 2432;

/// The channel (CTM) header before each message.
const CTM_BYTES: usize = 12;

/// The message header after it.
const HEADER_BYTES: usize = 16;

/// One radial's reflectivity.
#[derive(Debug, Clone, PartialEq)]
pub struct Radial {
    /// Clockwise from north, degrees.
    pub azimuth_deg: f32,
    pub elevation_deg: f32,
    /// One code per gate (see [`ReflectivitySweep::dbz`]).
    pub codes: Vec<u8>,
}

/// One elevation cut's reflectivity.
#[derive(Debug, Clone, PartialEq)]
pub struct ReflectivitySweep {
    /// The cut's place in the VCP, from 1. Split cuts and SAILS repeats
    /// share an angle under different numbers.
    pub elevation_number: u8,
    /// The radials' mean elevation, degrees.
    pub elevation_deg: f32,
    /// The first radial's time, Unix ms.
    pub start_ms: i64,
    /// The centre of the first gate, km.
    pub first_gate_km: f32,
    pub gate_km: f32,
    pub scale: f32,
    pub offset: f32,
    /// In the order received (by azimuth, from wherever the cut started).
    pub radials: Vec<Radial>,
}

impl ReflectivitySweep {
    /// The reflectivity of `code`, or `None` below the threshold or range
    /// folded.
    pub fn dbz(&self, code: u8) -> Option<f32> {
        (code >= 2).then(|| (f32::from(code) - self.offset) / self.scale)
    }

    /// The most gates in any radial.
    pub fn gates(&self) -> usize {
        self.radials.iter().map(|r| r.codes.len()).max().unwrap_or(0)
    }
}

/// A volume's reflectivity sweeps, in scan order.
#[derive(Debug, Clone, PartialEq)]
pub struct Level2Volume {
    /// The ICAO (`KTBW`).
    pub site: String,
    /// The volume header's time, Unix ms (the volume's start).
    pub start_ms: i64,
    pub vcp: Option<u16>,
    pub lat: f32,
    pub lon: f32,
    /// The site's height above sea level, m.
    pub height_m: f32,
    pub sweeps: Vec<ReflectivitySweep>,
}

fn be_u16(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn be_u32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn be_f32(b: &[u8], at: usize) -> Option<f32> {
    Some(f32::from_bits(be_u32(b, at)?))
}

/// Unix ms from a Level II date (days, 1 = 1970-01-01) and ms of the day.
fn epoch_ms(date: u16, ms: u32) -> i64 {
    (i64::from(date) - 1) * 86_400_000 + i64::from(ms)
}

/// Decodes the reflectivity of an Archive II volume.
pub fn decode(bytes: &[u8]) -> Result<Level2Volume, Level2Error> {
    let mut volume = Level2Volume {
        site: String::new(),
        start_ms: 0,
        vcp: None,
        lat: 0.0,
        lon: 0.0,
        height_m: 0.0,
        sweeps: Vec::new(),
    };
    let mut pos = 0;
    if bytes.starts_with(b"AR2V") {
        if bytes.len() < 24 {
            return Err(Level2Error::NotArchive2);
        }
        volume.start_ms = epoch_ms(be_u32(bytes, 12).unwrap_or(0) as u16, be_u32(bytes, 16).unwrap_or(0));
        volume.site = String::from_utf8_lossy(&bytes[20..24]).trim().to_owned();
        pos = 24;
    } else if bytes.get(4..7) != Some(b"BZh") {
        return Err(Level2Error::NotArchive2);
    }

    // The records' spans, up to the last whole one (a volume cut short
    // keeps the records before the cut).
    let mut spans = Vec::new();
    while pos + 4 <= bytes.len() {
        let size = (be_u32(bytes, pos).unwrap_or(0) as i32).unsigned_abs() as usize;
        let start = pos + 4;
        pos = start + size;
        if start + size > bytes.len() {
            break;
        }
        spans.push(start..start + size);
    }

    // Decompressed a batch at a time, a record per core (bzip2 is most of
    // the decode), then read in order: a corrupt record ends the volume
    // there, or fails it if no radial came before.
    let mut index = 0;
    'records: for batch in spans.chunks(decode_workers()) {
        for record in inflate_all(bytes, batch) {
            match record {
                Ok(record) => read_messages(&record, &mut volume),
                Err(source) if volume.sweeps.is_empty() => return Err(Level2Error::Bzip2 { record: index, source }),
                Err(_) => break 'records,
            }
            index += 1;
        }
    }

    for sweep in &mut volume.sweeps {
        let n = sweep.radials.len().max(1) as f32;
        sweep.elevation_deg = sweep.radials.iter().map(|r| r.elevation_deg).sum::<f32>() / n;
    }
    volume.sweeps.retain(|s| !s.radials.is_empty());
    if volume.sweeps.is_empty() {
        return Err(Level2Error::NoReflectivity);
    }
    if volume.start_ms == 0 {
        volume.start_ms = volume.sweeps[0].start_ms;
    }
    Ok(volume)
}

/// Records decompressed at once: one per core, up to 16 (about 20 MB
/// decompressed); one on the web, which has no threads.
fn decode_workers() -> usize {
    #[cfg(target_arch = "wasm32")]
    {
        1
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::thread::available_parallelism().map_or(1, |n| n.get()).clamp(1, 16)
    }
}

fn inflate(compressed: &[u8]) -> std::io::Result<Vec<u8>> {
    let mut record = Vec::new();
    bzip2::read::BzDecoder::new(compressed).take(MAX_RECORD_BYTES).read_to_end(&mut record)?;
    Ok(record)
}

/// The records at `spans`, decompressed in parallel when there are several.
fn inflate_all(bytes: &[u8], spans: &[std::ops::Range<usize>]) -> Vec<std::io::Result<Vec<u8>>> {
    if spans.len() < 2 {
        return spans.iter().map(|r| inflate(&bytes[r.clone()])).collect();
    }
    std::thread::scope(|scope| {
        let workers: Vec<_> = spans.iter().map(|r| scope.spawn(move || inflate(&bytes[r.clone()]))).collect();
        workers
            .into_iter()
            .map(|w| w.join().unwrap_or_else(|_| Err(std::io::Error::other("bzip2 worker panicked"))))
            .collect()
    })
}

/// Walks a decompressed record's messages, adding each Message 31's
/// reflectivity to `volume`.
fn read_messages(record: &[u8], volume: &mut Level2Volume) {
    let mut p = 0;
    while p + CTM_BYTES + HEADER_BYTES <= record.len() {
        let header = p + CTM_BYTES;
        let size_hw = usize::from(be_u16(record, header).unwrap_or(0));
        let kind = record[header + 3];
        if kind == 31 {
            let end = (header + size_hw * 2).min(record.len());
            if size_hw * 2 > HEADER_BYTES {
                read_radial(&record[header + HEADER_BYTES..end], volume);
            }
            p = header + (size_hw * 2).max(HEADER_BYTES);
        } else {
            p += SLOT_BYTES;
        }
    }
}

/// Reads one Message 31 (from its data header) into `volume`.
fn read_radial(m: &[u8], volume: &mut Level2Volume) -> Option<()> {
    let time_ms = be_u32(m, 4)?;
    let date = be_u16(m, 8)?;
    let azimuth_deg = be_f32(m, 12)?;
    let elevation_number = *m.get(22)?;
    let elevation_deg = be_f32(m, 24)?;
    let blocks = usize::from(be_u16(m, 30)?).min(16);
    if volume.site.is_empty() {
        volume.site = String::from_utf8_lossy(m.get(0..4)?).trim().to_owned();
    }

    let mut reflectivity = None;
    for b in 0..blocks {
        let at = be_u32(m, 32 + 4 * b)? as usize;
        match m.get(at..at + 4)? {
            b"RVOL" if volume.vcp.is_none() => {
                volume.lat = be_f32(m, at + 8)?;
                volume.lon = be_f32(m, at + 12)?;
                volume.height_m = f32::from(be_u16(m, at + 16)? as i16);
                volume.vcp = be_u16(m, at + 40);
            }
            b"DREF" => {
                let gates = usize::from(be_u16(m, at + 8)?);
                let first_m = be_u16(m, at + 10)? as i16;
                let gate_m = be_u16(m, at + 12)?;
                let word_bits = *m.get(at + 19)?;
                let scale = be_f32(m, at + 20)?;
                let offset = be_f32(m, at + 24)?;
                // Reflectivity is 8-bit; anything else isn't read.
                if word_bits != 8 || scale <= 0.0 {
                    continue;
                }
                let codes = m.get(at + 28..at + 28 + gates)?.to_vec();
                reflectivity = Some((f32::from(first_m) / 1000.0, f32::from(gate_m) / 1000.0, scale, offset, codes));
            }
            _ => {}
        }
    }
    let (first_gate_km, gate_km, scale, offset, codes) = reflectivity?;

    let sweep = match volume.sweeps.iter_mut().rposition(|s| s.elevation_number == elevation_number) {
        // A cut's radials arrive together; the same number again later is
        // a new cut only in a malformed volume, so it joins the first.
        Some(i) => &mut volume.sweeps[i],
        None => {
            volume.sweeps.push(ReflectivitySweep {
                elevation_number,
                elevation_deg,
                start_ms: epoch_ms(date, time_ms),
                first_gate_km,
                gate_km,
                scale,
                offset,
                radials: Vec::new(),
            });
            volume.sweeps.last_mut()?
        }
    };
    sweep.radials.push(Radial { azimuth_deg, elevation_deg, codes });
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn epoch_from_level2_date() {
        // 2022-09-28 is day 19263 since 1970-01-01, so date 19264.
        assert_eq!(epoch_ms(19264, 68_502_087), 1_664_391_702_087);
    }

    #[test]
    fn not_a_volume() {
        assert!(matches!(decode(b"hello world, not radar"), Err(Level2Error::NotArchive2)));
        assert!(matches!(decode(b"AR2V0006."), Err(Level2Error::NotArchive2)));
    }

    #[test]
    fn dbz_codes() {
        let sweep = ReflectivitySweep {
            elevation_number: 1,
            elevation_deg: 0.5,
            start_ms: 0,
            first_gate_km: 2.125,
            gate_km: 0.25,
            scale: 2.0,
            offset: 66.0,
            radials: Vec::new(),
        };
        assert_eq!(sweep.dbz(0), None);
        assert_eq!(sweep.dbz(1), None);
        assert_eq!(sweep.dbz(2), Some(-32.0));
        assert_eq!(sweep.dbz(66), Some(0.0));
        assert_eq!(sweep.dbz(166), Some(50.0));
    }
}
