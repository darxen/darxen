//! ZIP code centroids: the Census ZCTA gazetteer's internal points, embedded
//! as `data/zcta.bin` (see `data/README.md`) and searched in place.

use crate::geo::LatLon;

/// The table: `DXZC`, `u16` version, `u32` count, then sorted 12-byte
/// records (`u32` ZIP, `i32` lat × 1e5, `i32` lon × 1e5), little-endian.
static TABLE: &[u8] = include_bytes!("../data/zcta.bin");

const HEADER: usize = 10;
const RECORD: usize = 12;

fn records() -> &'static [u8] {
    debug_assert!(TABLE.starts_with(b"DXZC") && TABLE[4..6] == 1u16.to_le_bytes());
    &TABLE[HEADER..]
}

fn word(record: &[u8], at: usize) -> [u8; 4] {
    record[at..at + 4].try_into().expect("4 bytes")
}

/// How many ZIP codes the table holds.
pub fn count() -> usize {
    records().len() / RECORD
}

/// The centroid of ZIP code `zip` (five digits).
pub fn centroid(zip: &str) -> Option<LatLon> {
    let zip = zip.trim();
    if zip.len() != 5 || !zip.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let key: u32 = zip.parse().ok()?;
    let table = records();
    let (mut lo, mut hi) = (0, table.len() / RECORD);
    while lo < hi {
        let mid = (lo + hi) / 2;
        let record = &table[mid * RECORD..(mid + 1) * RECORD];
        match u32::from_le_bytes(word(record, 0)).cmp(&key) {
            std::cmp::Ordering::Less => lo = mid + 1,
            std::cmp::Ordering::Greater => hi = mid,
            std::cmp::Ordering::Equal => {
                let degrees = |at| f64::from(i32::from_le_bytes(word(record, at))) / 1e5;
                return Some(LatLon::new(degrees(4), degrees(8)));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_is_whole_and_sorted() {
        assert_eq!(&TABLE[..4], b"DXZC");
        let n = u32::from_le_bytes(TABLE[6..10].try_into().unwrap()) as usize;
        assert_eq!(n, count());
        assert_eq!(records().len(), n * RECORD);
        assert!(n > 33_000, "{n}");
        let zips: Vec<u32> = records().chunks(RECORD).map(|r| u32::from_le_bytes(word(r, 0))).collect();
        assert!(zips.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn bad_keys_find_nothing() {
        for zip in ["", "3361", "336120", "3361a", "00000", "99999"] {
            assert_eq!(centroid(zip), None, "{zip:?}");
        }
        assert!(centroid(" 33612 ").is_some(), "trimmed");
        assert!(centroid("00601").is_some(), "the first record");
    }
}
