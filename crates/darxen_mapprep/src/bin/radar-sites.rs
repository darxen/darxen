//! Converts NCEI HOMR's `nexrad-stations.txt` into the radar site table
//! `darxen_core` embeds (`crates/darxen_core/data/radar_sites.csv`).
//!
//! ```text
//! radar-sites [--check-tgftp] <nexrad-stations.txt> > crates/darxen_core/data/radar_sites.csv
//! ```
//!
//! The station file is fixed-width with a header row and a row of dashes
//! under it; the columns are found from those two rows instead of hard-coded
//! offsets. Only `NEXRAD` (WSR-88D) and `TDWR` stations are kept.
//!
//! `--check-tgftp` lists `DS.p94r0` and `DS.180z0` on the NWS server and
//! drops stations with no `SI.<id>` directory there (test and decommissioned
//! radars), printing the dropped ids on stderr. It also lists `DS.p94rx`
//! (tilts below 0.5°) and fails if the sites there differ from
//! `darxen_fetch::catalog::SUB_HALF_DEGREE_SITES`, printing the list to put
//! in the table.

use std::{collections::BTreeSet, fmt::Write as _, process::ExitCode};

use anyhow::{bail, Context, Result};
use darxen_fetch::{catalog::SUB_HALF_DEGREE_SITES, remote::FtpRemote, RADAR_ROOT};

/// Where the station file comes from, for the CSV header.
const SOURCE_URL: &str = "https://www.ncei.noaa.gov/access/homr/file/nexrad-stations.txt";

/// The product directories `--check-tgftp` lists, one per network.
const CHECK_DIRS: [(&str, &str); 2] = [("wsr88d", "DS.p94r0"), ("tdwr", "DS.180z0")];

/// The directory whose sites publish tilts below 0.5°.
const SUB_HALF_DIR: &str = "DS.p94rx";

/// Name words kept upper case when the name is title-cased.
const ACRONYMS: [&str; 10] = ["AB", "AFB", "AP", "FAA", "JFK", "NSSL", "NW", "RDA", "ROC", "WFO"];

#[derive(Debug, Clone, PartialEq)]
struct Station {
    icao: String,
    network: &'static str,
    name: String,
    state: String,
    lat: String,
    lon: String,
    elevation_ft: String,
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("radar-sites: {e:#}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<()> {
    let mut check = false;
    let mut path = None;
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "--check-tgftp" => check = true,
            _ if path.is_none() => path = Some(arg),
            _ => bail!("usage: radar-sites [--check-tgftp] <nexrad-stations.txt>"),
        }
    }
    let path = path.context("usage: radar-sites [--check-tgftp] <nexrad-stations.txt>")?;
    let text = std::fs::read_to_string(&path).with_context(|| format!("reading {path}"))?;
    let mut stations = parse_stations(&text)?;
    if check {
        let remote = FtpRemote::shared();
        let mut served = BTreeSet::new();
        for (network, dir) in CHECK_DIRS {
            let lines = remote.list_dir(&format!("{RADAR_ROOT}/{dir}/")).with_context(|| format!("listing {dir}"))?;
            served.extend(site_dirs(&lines).into_iter().map(|site| (network, site)));
        }
        let before = stations.len();
        stations.retain(|s| {
            let keep = served.contains(&(s.network, s.icao.to_ascii_lowercase()));
            if !keep {
                eprintln!("radar-sites: dropping {} ({}): no SI.{} on tgftp", s.icao, s.name, s.icao.to_ascii_lowercase());
            }
            keep
        });
        eprintln!("radar-sites: dropped {} of {before} stations not served on tgftp", before - stations.len());

        let lines = remote
            .list_dir(&format!("{RADAR_ROOT}/{SUB_HALF_DIR}/"))
            .with_context(|| format!("listing {SUB_HALF_DIR}"))?;
        if let Some(problem) = sub_half_mismatch(&site_dirs(&lines)) {
            bail!("{problem}");
        }
        eprintln!("radar-sites: {SUB_HALF_DIR} matches SUB_HALF_DEGREE_SITES");
    }
    print!("{}", to_csv(&stations, check));
    Ok(())
}

/// Why the sites serving [`SUB_HALF_DIR`] (lower case, as [`site_dirs`]
/// gives them) differ from `SUB_HALF_DEGREE_SITES`; `None` when they agree.
fn sub_half_mismatch(served: &[String]) -> Option<String> {
    let served: BTreeSet<String> = served.iter().map(|s| s.to_ascii_uppercase()).collect();
    let table: BTreeSet<String> = SUB_HALF_DEGREE_SITES.iter().map(|(icao, _)| (*icao).to_owned()).collect();
    (served != table).then(|| {
        let list = |set: &BTreeSet<String>| set.iter().cloned().collect::<Vec<_>>().join(", ");
        format!(
            "{SUB_HALF_DIR} is served for [{}] but SUB_HALF_DEGREE_SITES in crates/darxen_fetch/src/catalog.rs lists [{}]; update the table",
            list(&served),
            list(&table)
        )
    })
}

/// The `SI.xxxx` names in `LIST` lines, lower case and without `SI.`.
fn site_dirs(lines: &[String]) -> Vec<String> {
    lines
        .iter()
        .filter_map(|line| line.split_whitespace().last())
        .filter_map(|name| name.strip_prefix("SI."))
        .map(str::to_ascii_lowercase)
        .collect()
}

/// Parses the fixed-width station file: column spans come from the dash row.
fn parse_stations(text: &str) -> Result<Vec<Station>> {
    let mut lines = text.lines().map(|l| l.trim_end_matches('\r'));
    let header = lines.next().context("empty station file")?;
    let dashes = lines.next().context("no dash row under the header")?;
    let spans: Vec<(usize, usize)> = dash_spans(dashes);
    let column = |name: &str| -> Result<(usize, usize)> {
        spans
            .iter()
            .copied()
            .find(|&(start, end)| header.get(start..end.min(header.len())).is_some_and(|h| h.trim() == name))
            .with_context(|| format!("no {name} column"))
    };
    let [icao, name, state, lat, lon, elev, kind] =
        ["ICAO", "NAME", "ST", "LAT", "LON", "ELEV", "STNTYPE"].map(column);
    let (icao, name, state, lat, lon, elev, kind) = (icao?, name?, state?, lat?, lon?, elev?, kind?);

    let field = |line: &str, (start, end): (usize, usize)| -> String {
        line.get(start.min(line.len())..end.min(line.len())).unwrap_or("").trim().to_owned()
    };
    let mut stations = Vec::new();
    for line in lines.filter(|l| !l.trim().is_empty()) {
        let network = match field(line, kind).as_str() {
            "NEXRAD" => "wsr88d",
            "TDWR" => "tdwr",
            _ => continue,
        };
        let station = Station {
            icao: field(line, icao),
            network,
            name: title_case(&field(line, name)),
            state: field(line, state),
            lat: field(line, lat),
            lon: field(line, lon),
            elevation_ft: field(line, elev),
        };
        if station.icao.len() != 4 || !station.icao.bytes().all(|b| b.is_ascii_uppercase()) {
            bail!("bad ICAO in {line:?}");
        }
        for (what, value) in [("LAT", &station.lat), ("LON", &station.lon), ("ELEV", &station.elevation_ft)] {
            value.parse::<f64>().with_context(|| format!("bad {what} for {}: {value:?}", station.icao))?;
        }
        stations.push(station);
    }
    stations.sort_by(|a, b| a.icao.cmp(&b.icao));
    if let Some(w) = stations.windows(2).find(|w| w[0].icao == w[1].icao) {
        bail!("duplicate station {}", w[0].icao);
    }
    Ok(stations)
}

/// `[start, end)` of each run of dashes.
fn dash_spans(dashes: &str) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    let mut start = None;
    for (i, b) in dashes.bytes().chain(std::iter::once(b' ')).enumerate() {
        match (b == b'-', start) {
            (true, None) => start = Some(i),
            (false, Some(s)) => {
                spans.push((s, i));
                start = None;
            }
            _ => {}
        }
    }
    spans
}

/// `NORFOLK RICH` → `Norfolk Rich`; acronyms such as `AFB` stay upper case.
fn title_case(name: &str) -> String {
    name.split_whitespace()
        .map(|word| {
            if ACRONYMS.contains(&word) {
                word.to_owned()
            } else {
                let mut chars = word.chars();
                chars.next().map(|c| c.to_uppercase().chain(chars.flat_map(char::to_lowercase)).collect()).unwrap_or_default()
            }
        })
        .collect::<Vec<String>>()
        .join(" ")
}

fn to_csv(stations: &[Station], checked: bool) -> String {
    let mut out = String::new();
    out.push_str("# WSR-88D and TDWR radar sites, generated by `radar-sites` (crates/darxen_mapprep).\n");
    let _ = writeln!(out, "# Source: {SOURCE_URL} (NCEI HOMR), fetched 2026-11-19.");
    if checked {
        out.push_str("# Filtered with --check-tgftp: only sites with a DS.p94r0 / DS.180z0 directory on tgftp.\n");
    }
    out.push_str("icao,network,name,state,lat,lon,elevation_ft\n");
    for s in stations {
        let _ = writeln!(out, "{},{},{},{},{},{},{}", s.icao, s.network, s.name, s.state, s.lat, s.lon, s.elevation_ft);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "NCDCID   ICAO WBAN  NAME                           ST LAT       LON        ELEV   STNTYPE   \r\n\
-------- ---- ----- ------------------------------ -- --------- ---------- ------ ----------\r\n\
30001914 KRIW 24061 RIVERTON                       WY 43.066089 -108.4773  5633   NEXRAD    \r\n\
30112653 TADW       ANDREWS AFB                    MD 38.695    -76.845    344    TDWR      \r\n\
99999999 XXXX       SOMETHING ELSE                 MD 38.695    -76.845    344    OTHER     \r\n";

    #[test]
    fn columns_come_from_the_header_and_dash_rows() {
        let stations = parse_stations(SAMPLE).unwrap();
        assert_eq!(stations.len(), 2, "only NEXRAD and TDWR rows");
        assert_eq!(
            stations[0],
            Station {
                icao: "KRIW".into(),
                network: "wsr88d",
                name: "Riverton".into(),
                state: "WY".into(),
                lat: "43.066089".into(),
                lon: "-108.4773".into(),
                elevation_ft: "5633".into(),
            }
        );
        assert_eq!((stations[1].icao.as_str(), stations[1].name.as_str()), ("TADW", "Andrews AFB"));
        assert!(to_csv(&stations, false).ends_with("TADW,tdwr,Andrews AFB,MD,38.695,-76.845,344\n"));
    }

    #[test]
    fn site_directories_from_list_lines() {
        let lines = ["drwxrwxr-x 2 0 0 4096 Nov 19 18:00 SI.ktbw".to_owned(), "-rw-r--r-- 1 0 0 1 Nov 19 x.txt".to_owned()];
        assert_eq!(site_dirs(&lines), ["ktbw"]);
    }

    #[test]
    fn sub_half_degree_sites_are_checked_against_the_table() {
        let sites = |s: &[&str]| s.iter().map(|&x| x.to_owned()).collect::<Vec<_>>();
        assert_eq!(sub_half_mismatch(&sites(&["kmsx", "kfsx", "kgjx", "kmax"])), None);
        let problem = sub_half_mismatch(&sites(&["kfsx", "kgjx", "kmax", "kmsx", "kxyz"])).unwrap();
        assert!(problem.contains("[KFSX, KGJX, KMAX, KMSX, KXYZ]"), "{problem}");
        assert!(sub_half_mismatch(&sites(&["kmax"])).is_some());
    }
}
