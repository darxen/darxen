//! Converts the Census ZCTA gazetteer into the ZIP centroid table
//! `darxen_core` embeds (`crates/darxen_core/data/zcta.bin`).
//!
//! ```text
//! zcta 2026_Gaz_zcta_national.txt > crates/darxen_core/data/zcta.bin
//! ```
//!
//! The gazetteer is pipe-delimited with a header row; the `GEOID`,
//! `INTPTLAT` and `INTPTLONG` columns are found from the header. The output
//! is `darxen_core::zip`'s format: the magic `DXZC`, a `u16` version (1), a
//! `u32` count, then one 12-byte record per ZIP, sorted: `u32` ZIP, `i32`
//! latitude × 1e5 and `i32` longitude × 1e5, all little-endian.

use std::{io::Write as _, process::ExitCode};

use clap::Parser;
use anyhow::{bail, Context, Result};

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("zcta: {e:#}");
            ExitCode::FAILURE
        }
    }
}

/// Converts the Census ZCTA gazetteer into the ZIP centroid table (to stdout).
#[derive(Parser)]
#[command(name = "zcta")]
struct Args {
    /// `Gaz_zcta_national.txt`.
    path: String,
}

fn run() -> Result<()> {
    let Args { path } = Args::parse();
    let text = std::fs::read_to_string(&path).with_context(|| format!("reading {path}"))?;
    let bytes = convert(&text)?;
    std::io::stdout().lock().write_all(&bytes).context("writing stdout")?;
    Ok(())
}

/// The table for gazetteer `text`.
fn convert(text: &str) -> Result<Vec<u8>> {
    let mut lines = text.lines();
    let header: Vec<&str> = lines.next().context("empty gazetteer")?.split('|').map(str::trim).collect();
    let column = |name: &str| header.iter().position(|h| *h == name).with_context(|| format!("no {name} column"));
    let (zip_col, lat_col, lon_col) = (column("GEOID")?, column("INTPTLAT")?, column("INTPTLONG")?);

    let mut records = Vec::new();
    for (i, line) in lines.enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let fields: Vec<&str> = line.split('|').map(str::trim).collect();
        let field = |c: usize| fields.get(c).copied().with_context(|| format!("row {}: too few columns", i + 2));
        let zip = field(zip_col)?;
        if zip.len() != 5 || !zip.bytes().all(|b| b.is_ascii_digit()) {
            bail!("row {}: ZIP {zip:?}", i + 2);
        }
        let degrees = |c: usize, max: f64| -> Result<i32> {
            let v: f64 = field(c)?.parse().with_context(|| format!("row {}: coordinate", i + 2))?;
            if !(-max..=max).contains(&v) {
                bail!("row {}: coordinate {v} out of range", i + 2);
            }
            Ok((v * 1e5).round() as i32)
        };
        records.push((zip.parse::<u32>()?, degrees(lat_col, 90.0)?, degrees(lon_col, 180.0)?));
    }
    records.sort_unstable();
    records.dedup_by_key(|r| r.0);

    let mut out = Vec::with_capacity(10 + 12 * records.len());
    out.extend_from_slice(b"DXZC");
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&u32::try_from(records.len())?.to_le_bytes());
    for (zip, lat, lon) in records {
        out.extend_from_slice(&zip.to_le_bytes());
        out.extend_from_slice(&lat.to_le_bytes());
        out.extend_from_slice(&lon.to_le_bytes());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_come_from_the_header() {
        let text = "INTPTLONG|GEOID|INTPTLAT\n-82.43|33612|28.05\n-66.749931|00601|18.180621\n";
        let bytes = convert(text).unwrap();
        assert_eq!(&bytes[..4], b"DXZC");
        assert_eq!(u32::from_le_bytes(bytes[6..10].try_into().unwrap()), 2);
        // Sorted: 00601 first.
        assert_eq!(u32::from_le_bytes(bytes[10..14].try_into().unwrap()), 601);
        assert_eq!(i32::from_le_bytes(bytes[14..18].try_into().unwrap()), 1_818_062);
        assert_eq!(i32::from_le_bytes(bytes[18..22].try_into().unwrap()), -6_674_993);
        assert!(convert("GEOID|INTPTLAT\n").is_err(), "no longitude column");
        assert!(convert("GEOID|INTPTLAT|INTPTLONG\n3361|1|1\n").is_err(), "short ZIP");
    }

    /// With `DARXEN_ZCTA_GAZETTEER` pointing at the gazetteer (not checked
    /// in), the tool reproduces the embedded table byte for byte.
    #[test]
    fn reproduces_the_checked_in_table() {
        let Ok(path) = std::env::var("DARXEN_ZCTA_GAZETTEER") else {
            eprintln!("DARXEN_ZCTA_GAZETTEER not set: skipped");
            return;
        };
        let text = std::fs::read_to_string(path).unwrap();
        let checked_in = include_bytes!("../../../darxen_core/data/zcta.bin");
        assert!(convert(&text).unwrap() == checked_in, "zcta.bin differs from the tool's output");
    }
}
