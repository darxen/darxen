//! Historical Level III products for notable weather events, downloaded into
//! an archive directory (`~/repos/darxen/archive/`, outside the git tree) for
//! replay ([`crate::remote::ArchiveRemote`]).
//!
//! Two public mirrors of NOAA's archive, neither needing an account:
//!
//! * [`AwsLevel3`] (`unidata-nexrad-level3`, from 2020-03-30): a flat bucket
//!   of single products, keyed `<SITE3>_<PRODUCT>_<YYYY>_<MM>_<DD>_<HH>_<MM>_<SS>`,
//!   listed an hour at a time.
//! * [`GcpDailyTar`] (`gcp-public-data-nexrad-l3`, back to the 1990s): one
//!   `.tar.Z` per site and day. LZW can't be read by range, so the whole
//!   archive is downloaded (into `<root>/.downloads/`) and streamed through
//!   `gzip -dc` (which reads `.Z`), keeping only the window's members of the
//!   wanted products. Members are named `KOUN_SDUS54_N0QTLX_201305202010`:
//!   origin, WMO heading, AWIPS id (product and site), minute.
//!
//! With `--level2`, an event also gets its sites' Level II volumes, from
//! [`Level2Archive`] (`unidata-nexrad-level2`, by day), for the 3D view's
//! reflectivity volume. Each is the bucket's object as is (6 to 20 MB a
//! volume, one every 4 to 10 minutes).
//!
//! ```text
//! archive/
//!   events.toml                            the queue (Event::parse_all)
//!   ian-2022/
//!     event.json                           written by Event::fetch
//!     KTBW/N0B/KTBW_N0B_20220928_190142.l3 raw bytes as archived
//!     KTBW/L2/KTBW20220928_190142_V06      Level II volumes (--level2)
//!   .downloads/                            GCP tarballs; safe to delete
//! ```
//!
//! [`Event::fetch`] is idempotent: a file already present at its listed size
//! is not downloaded again, downloads go to `*.part` and are renamed into
//! place, and `event.json` is rewritten from what is on disk.

use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Mutex,
    thread,
    time::Duration,
};

use darxen_core::storms::Point;
use chrono::{DateTime, Datelike, NaiveDate, NaiveDateTime, TimeZone, Timelike, Utc};
use serde_json::{json, Value};
use thiserror::Error;
use ureq::{config::Config, Agent};

/// What the archive requests identify themselves as: the tool, no person.
pub const USER_AGENT: &str = concat!("darxen-archive/", env!("CARGO_PKG_VERSION"));

pub use crate::level2::LEVEL2_BASE;
pub use crate::s3::AWS_BASE;
use crate::{
    level2::{day_prefix, Level2Key},
    s3::{query_encode, AwsKey, ListQuery, NotAListing, S3Object, S3Page},
};
pub const GCP_BUCKET_URL: &str = "https://storage.googleapis.com/gcp-public-data-nexrad-l3";
pub const GCP_LIST_URL: &str = "https://storage.googleapis.com/storage/v1/b/gcp-public-data-nexrad-l3/o";

/// The first day the AWS bucket has; earlier events come from GCP.
pub fn aws_first_day() -> NaiveDate {
    NaiveDate::from_ymd_opt(2020, 3, 30).expect("a valid date")
}

/// Requests in flight at once.
pub const CONCURRENCY: usize = 4;
/// Tries per request (transport errors and 5xx), backing off 1 s, 2 s, 4 s.
const ATTEMPTS: u32 = 4;
/// Largest single product accepted from AWS.
const MAX_FILE_BYTES: u64 = 16 << 20;

/// The archive's own files and directories.
pub const EVENTS_FILE: &str = "events.toml";
pub const EVENT_JSON: &str = "event.json";
pub const DOWNLOADS_DIR: &str = ".downloads";
/// Product file extension.
pub const EXTENSION: &str = "l3";
/// A site's Level II volumes: `<event>/<SITE>/L2/`.
pub const LEVEL2_DIR: &str = "L2";
/// Largest Level II volume accepted (a busy one is about 20 MB).
const MAX_VOLUME_BYTES: u64 = 96 << 20;
/// How long before the window a volume may start and still be fetched:
/// the one under way at the window's start.
const LEVEL2_LEAD_MINUTES: i64 = 12;

#[derive(Debug, Error)]
pub enum ArchiveError {
    #[error("{0}")]
    Config(String),
    #[error("{url}: {message}")]
    Http { url: String, message: String },
    #[error("{}: {source}", path.display())]
    Io { path: PathBuf, source: io::Error },
    #[error("{0}")]
    Tool(String),
}

impl From<NotAListing> for ArchiveError {
    fn from(e: NotAListing) -> Self {
        ArchiveError::Config(e.to_string())
    }
}

fn io_err(path: &Path) -> impl FnOnce(io::Error) -> ArchiveError + '_ {
    move |source| ArchiveError::Io { path: path.to_owned(), source }
}

// -- Events --------------------------------------------------------------------

/// Which products an event fetches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Products {
    /// [`SHOWCASE`]: what the app shows, with era fallbacks.
    Showcase,
    /// Everything the site published in the window.
    All,
    /// Exactly these (`N0B`, `N0G`, …).
    List(Vec<String>),
}

impl Products {
    /// `showcase`, `all`, or a comma-separated list.
    pub fn parse(text: &str) -> Result<Self, ArchiveError> {
        let text = text.trim();
        match text.to_ascii_lowercase().as_str() {
            "showcase" => return Ok(Products::Showcase),
            "all" => return Ok(Products::All),
            _ => {}
        }
        let list: Vec<String> = text.split(',').map(|p| p.trim().to_ascii_uppercase()).filter(|p| !p.is_empty()).collect();
        if list.is_empty() || list.iter().any(|p| p.len() != 3 || !p.bytes().all(|b| b.is_ascii_alphanumeric())) {
            return Err(ArchiveError::Config(format!("products {text:?}: expected showcase, all or a list like N0B,N0G")));
        }
        Ok(Products::List(list))
    }
}

/// Where an event's files come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceKind {
    Aws,
    Gcp,
}

impl SourceKind {
    pub fn name(self) -> &'static str {
        match self {
            SourceKind::Aws => "aws",
            SourceKind::Gcp => "gcp",
        }
    }

    /// AWS from its first day on, GCP before.
    pub fn for_start(start: DateTime<Utc>) -> Self {
        if start.date_naive() >= aws_first_day() { SourceKind::Aws } else { SourceKind::Gcp }
    }
}

/// One `[[event]]` of `events.toml`.
#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    /// Directory name: `ian-2022`.
    pub slug: String,
    pub title: String,
    /// ICAO ids, upper case.
    pub sites: Vec<String>,
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
    pub products: Products,
    /// The default replay time; the window's middle when not given.
    pub focus: Option<DateTime<Utc>>,
    /// Overrides the source chosen by date.
    pub source: Option<SourceKind>,
}

impl Event {
    pub fn focus_or_middle(&self) -> DateTime<Utc> {
        self.focus.unwrap_or(self.start + (self.end - self.start) / 2)
    }

    pub fn source(&self) -> SourceKind {
        self.source.unwrap_or_else(|| SourceKind::for_start(self.start))
    }
}

/// `2022-09-28T15:00Z`, `2022-09-28T15:00:00Z` or any RFC 3339 time.
pub fn parse_time(text: &str) -> Option<DateTime<Utc>> {
    let text = text.trim();
    if let Ok(t) = DateTime::parse_from_rfc3339(text) {
        return Some(t.with_timezone(&Utc));
    }
    let bare = text.strip_suffix('Z').or_else(|| text.strip_suffix('z')).unwrap_or(text);
    ["%Y-%m-%dT%H:%M", "%Y-%m-%dT%H:%M:%S", "%Y-%m-%d %H:%M"]
        .iter()
        .find_map(|f| NaiveDateTime::parse_from_str(bare, f).ok())
        .map(|t| Utc.from_utc_datetime(&t))
}

impl Event {
    /// The events of an `events.toml`.
    pub fn parse_all(text: &str) -> Result<Vec<Event>, ArchiveError> {
        let table: toml::Table = text.parse().map_err(|e| ArchiveError::Config(format!("{EVENTS_FILE}: {e}")))?;
        let Some(events) = table.get("event") else { return Ok(Vec::new()) };
        let events = events.as_array().ok_or_else(|| ArchiveError::Config("event: expected [[event]] tables".into()))?;
        let mut out = Vec::new();
        for (i, entry) in events.iter().enumerate() {
            let bad = |what: &str| ArchiveError::Config(format!("event {}: {what}", i + 1));
            let entry = entry.as_table().ok_or_else(|| bad("not a table"))?;
            let string = |key: &str| entry.get(key).and_then(|v| v.as_str());
            let slug = string("slug").ok_or_else(|| bad("missing slug"))?.to_owned();
            let bad = |what: &str| ArchiveError::Config(format!("event {slug}: {what}"));
            if slug.is_empty() || !slug.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
                return Err(bad("slug must be letters, digits, - and _"));
            }
            let time = |key: &str| -> Result<Option<DateTime<Utc>>, ArchiveError> {
                match string(key) {
                    None => Ok(None),
                    Some(t) => parse_time(t).map(Some).ok_or_else(|| bad(&format!("{key}: bad time {t:?}"))),
                }
            };
            let start = time("start")?.ok_or_else(|| bad("missing start"))?;
            let end = time("end")?.ok_or_else(|| bad("missing end"))?;
            if end <= start {
                return Err(bad("end must be after start"));
            }
            let sites: Vec<String> = entry
                .get("sites")
                .and_then(|v| v.as_array())
                .ok_or_else(|| bad("missing sites"))?
                .iter()
                .map(|s| {
                    s.as_str().map(|s| s.trim().to_ascii_uppercase()).ok_or_else(|| bad("sites: expected strings"))
                })
                .collect::<Result<_, _>>()?;
            if sites.is_empty() || sites.iter().any(|s| s.len() != 4 || !s.bytes().all(|b| b.is_ascii_alphanumeric())) {
                return Err(bad("sites: expected ICAO ids like KTBW"));
            }
            let products = match entry.get("products") {
                None => Products::Showcase,
                Some(toml::Value::String(s)) => Products::parse(s)?,
                Some(toml::Value::Array(list)) => Products::List(
                    list.iter()
                        .map(|p| {
                            p.as_str()
                                .map(|p| p.trim().to_ascii_uppercase())
                                .ok_or_else(|| bad("products: expected strings"))
                        })
                        .collect::<Result<_, _>>()?,
                ),
                Some(_) => return Err(bad("products: expected a string or a list")),
            };
            let source = match string("source") {
                None => None,
                Some("aws") => Some(SourceKind::Aws),
                Some("gcp") => Some(SourceKind::Gcp),
                Some(other) => return Err(bad(&format!("source {other:?}: expected aws or gcp"))),
            };
            let focus = time("focus")?;
            let title = string("title").unwrap_or(&slug).to_owned();
            out.push(Event { title, slug: slug.clone(), sites, start, end, products, focus, source });
        }
        let mut seen = BTreeSet::new();
        if let Some(dup) = out.iter().find(|e| !seen.insert(e.slug.clone())) {
            return Err(ArchiveError::Config(format!("event {}: slug used twice", dup.slug)));
        }
        Ok(out)
    }
}

// -- Shots ---------------------------------------------------------------------

/// The framing presets file in an event directory.
pub const SHOTS_FILE: &str = "shots.toml";

/// A framing preset for `darxen-render --shot <name>` (`[[shot]]` in
/// `<event>/shots.toml`): what to draw and how. Unset fields keep the
/// command line's (or its defaults).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Shot {
    pub name: String,
    pub site: Option<String>,
    pub product: Option<String>,
    pub at: Option<DateTime<Utc>>,
    /// `WxH`.
    pub size: Option<ImageSize>,
    pub zoom: Option<f32>,
    /// The view's centre.
    pub center: Option<Point>,
    pub annotations: Option<bool>,
    pub frames: Option<usize>,
    /// Relative to the current directory.
    pub output: Option<PathBuf>,
}

/// An image size, in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImageSize {
    pub width_px: u32,
    pub height_px: u32,
}

impl Shot {
    /// The shots of a `shots.toml`.
    pub fn parse_all(text: &str) -> Result<Vec<Shot>, ArchiveError> {
        let table: toml::Table = text.parse().map_err(|e| ArchiveError::Config(format!("{SHOTS_FILE}: {e}")))?;
        let Some(shots) = table.get("shot") else { return Ok(Vec::new()) };
        let shots = shots.as_array().ok_or_else(|| ArchiveError::Config("shot: expected [[shot]] tables".into()))?;
        shots
            .iter()
            .enumerate()
            .map(|(i, shot)| {
                let bad = |what: String| ArchiveError::Config(format!("{SHOTS_FILE}: shot {}: {what}", i + 1));
                let shot = shot.as_table().ok_or_else(|| bad("not a table".into()))?;
                let string = |key: &str| shot.get(key).and_then(|v| v.as_str()).map(str::to_owned);
                let number =
                    |key: &str| shot.get(key).and_then(|v| v.as_float().or_else(|| v.as_integer().map(|i| i as f64)));
                let name = string("name").ok_or_else(|| bad("missing name".into()))?;
                let size = match string("size") {
                    None => None,
                    Some(s) => {
                        let (w, h) = s.split_once(['x', 'X']).ok_or_else(|| bad(format!("size {s:?}: expected WxH")))?;
                        Some(ImageSize {
                            width_px: w.parse().map_err(|_| bad(format!("size {s:?}")))?,
                            height_px: h.parse().map_err(|_| bad(format!("size {s:?}")))?,
                        })
                    }
                };
                let center = match shot.get("center-km") {
                    None => None,
                    Some(v) => {
                        let pair: Vec<f64> = v
                            .as_array()
                            .map(|a| {
                                a.iter()
                                    .filter_map(|x| x.as_float().or_else(|| x.as_integer().map(|i| i as f64)))
                                    .collect()
                            })
                            .unwrap_or_default();
                        let [east, north] = pair[..] else {
                            return Err(bad("center-km: expected [east, north]".into()));
                        };
                        Some(Point { x_km: east as f32, y_km: north as f32 })
                    }
                };
                let at = match string("at") {
                    None => None,
                    Some(t) => Some(parse_time(&t).ok_or_else(|| bad(format!("at {t:?}: bad time")))?),
                };
                Ok(Shot {
                    site: string("site").map(|s| s.to_ascii_uppercase()),
                    product: string("product"),
                    at,
                    size,
                    zoom: number("zoom").map(|z| z as f32),
                    center,
                    annotations: shot.get("annotations").and_then(|v| v.as_bool()),
                    frames: shot.get("frames").and_then(|v| v.as_integer()).map(|n| n.max(1) as usize),
                    output: string("output").map(PathBuf::from),
                    name,
                })
            })
            .collect()
    }

    /// The shot `name` of `<event_dir>/shots.toml`.
    pub fn load(event_dir: &Path, name: &str) -> Result<Shot, ArchiveError> {
        let path = event_dir.join(SHOTS_FILE);
        let text = fs::read_to_string(&path).map_err(io_err(&path))?;
        let shots = Shot::parse_all(&text)?;
        let names: Vec<&str> = shots.iter().map(|s| s.name.as_str()).collect();
        shots
            .iter()
            .find(|s| s.name == name)
            .cloned()
            .ok_or_else(|| {
                ArchiveError::Config(format!("{}: no shot {name:?} (have {})", path.display(), names.join(", ")))
            })
    }
}

// -- Names ---------------------------------------------------------------------

/// One archived product file.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ArchiveFile {
    /// ICAO id: `KTBW`.
    pub site: String,
    /// `N0B`.
    pub product: String,
    /// From the archive key (to the second on AWS, the minute on GCP).
    pub time: DateTime<Utc>,
    /// Size as listed, where the source lists it.
    pub size: Option<u64>,
    /// The AWS key, or the GCP member name.
    pub key: String,
}

impl ArchiveFile {
    /// `KTBW_N0B_20220928_190142.l3`.
    pub fn file_name(&self) -> String {
        format!("{}_{}_{}.{EXTENSION}", self.site, self.product, self.time.format("%Y%m%d_%H%M%S"))
    }

    /// `KTBW/N0B/KTBW_N0B_20220928_190142.l3`, below the event directory.
    pub fn rel_path(&self) -> PathBuf {
        PathBuf::from(&self.site).join(&self.product).join(self.file_name())
    }

    /// `TBW_N0B_2022_09_28_19_01_42`, a key of `site` (`KTBW`, whose last three
    /// letters are the key's site).
    pub fn from_aws_key(key: &str, site: &str, size: Option<u64>) -> Option<ArchiveFile> {
        let parsed = AwsKey::parse(key)?;
        if !parsed.is_site(site) {
            return None;
        }
        Some(ArchiveFile { site: site.to_ascii_uppercase(), product: parsed.product, time: parsed.time, size, key: key.to_owned() })
    }

    /// `KOUN_SDUS54_N0QTLX_201305202010`, a member of `site`'s GCP archive.
    pub fn from_gcp_member(name: &str, site: &str) -> Option<ArchiveFile> {
        let base = name.rsplit('/').next()?;
        let parts: Vec<&str> = base.split('_').collect();
        let [_origin, _heading, awips, stamp] = parts[..] else { return None };
        if awips.len() != 6 || !site.get(1..).is_some_and(|tail| tail.eq_ignore_ascii_case(&awips[3..])) {
            return None;
        }
        let t = NaiveDateTime::parse_from_str(stamp, "%Y%m%d%H%M").ok()?;
        Some(ArchiveFile {
            site: site.to_ascii_uppercase(),
            product: awips[..3].to_ascii_uppercase(),
            time: Utc.from_utc_datetime(&t),
            size: None,
            key: name.to_owned(),
        })
    }
}

/// What an archived file's name ([`ArchiveFile::file_name`]) says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveName {
    /// ICAO id: `KTBW`.
    pub site: String,
    /// `N0B`.
    pub product: String,
    pub time: DateTime<Utc>,
}

impl ArchiveName {
    /// `KTBW_N0B_20220928_190142.l3`; `None` for anything else.
    pub fn parse(name: &str) -> Option<ArchiveName> {
        let stem = name.strip_suffix(&format!(".{EXTENSION}"))?;
        let parts: Vec<&str> = stem.split('_').collect();
        let [site, product, date, time] = parts[..] else { return None };
        let t = NaiveDateTime::parse_from_str(&format!("{date}{time}"), "%Y%m%d%H%M%S").ok()?;
        Some(ArchiveName { site: site.to_owned(), product: product.to_owned(), time: Utc.from_utc_datetime(&t) })
    }
}

// -- Products --------------------------------------------------------------------

/// The showcase set: each group is one product, the first alternative the
/// window has. N0B/N0G (153/154, super resolution) replaced N0Q/N0U (94/99)
/// in the archive in mid-2022, so the pairs pick the era's own. Echo tops
/// and VIL take both the enhanced (EET, DVL) and the legacy (NET, NVL)
/// products: the app draws both.
pub const SHOWCASE: &[&[&str]] = &[
    &["N0B", "N0Q"],
    &["N0G", "N0U"],
    &["N0S"],
    &["N0C"],
    &["N0X"],
    &["N0K"],
    &["HHC"],
    &["NAB", "NAQ"],
    &["NAG", "NAU"],
    &["N1B", "N1Q"],
    &["N1G", "N1U"],
    &["N1S"],
    &["N1C"],
    &["NBB", "NBQ"],
    &["NBU"],
    &["N2B", "N2Q"],
    &["N2U"],
    &["N3B", "N3Q"],
    &["N3U"],
    &["NCR"],
    &["NCZ"],
    &["EET"],
    &["NET"],
    &["DVL"],
    &["NVL"],
    &["DTA"],
    &["DAA"],
    &["OHA"],
    &["NST"],
    &["NHI"],
    &["NMD"],
    &["NTV"],
    &["NML"],
    &["N0Z"],
];

/// Every product a showcase fetch may take.
pub fn showcase_candidates() -> Vec<String> {
    SHOWCASE.iter().flat_map(|g| g.iter()).map(|p| (*p).to_owned()).collect()
}

/// The showcase products, given the ones the window has.
pub fn select_showcase(available: &BTreeSet<String>) -> Vec<String> {
    SHOWCASE.iter().filter_map(|group| group.iter().find(|p| available.contains(**p))).map(|p| (*p).to_owned()).collect()
}

// -- HTTP ------------------------------------------------------------------------

struct Http {
    agent: Agent,
}

enum Got {
    Ok(ureq::http::Response<ureq::Body>),
    NotFound,
}

impl Http {
    fn new() -> Self {
        let agent = Config::builder()
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_recv_body(Some(Duration::from_secs(120)))
            .user_agent(USER_AGENT)
            .build()
            .into();
        Http { agent }
    }

    /// GET with retries for transport errors and server errors.
    fn get(&self, url: &str) -> Result<Got, ArchiveError> {
        let mut last = String::new();
        for attempt in 0..ATTEMPTS {
            if attempt > 0 {
                thread::sleep(Duration::from_secs(1 << (attempt - 1)));
            }
            let _span = darxen_perf::span("net", "GET").with("via", "archive").with("url", url).with("attempt", attempt);
            match self.agent.get(url).call() {
                Ok(response) => match response.status().as_u16() {
                    200 | 206 => return Ok(Got::Ok(response)),
                    403 | 404 => return Ok(Got::NotFound),
                    status @ (429 | 500..) => last = format!("HTTP {status}"),
                    status => return Err(ArchiveError::Http { url: url.to_owned(), message: format!("HTTP {status}") }),
                },
                Err(e) => last = e.to_string(),
            }
        }
        Err(ArchiveError::Http { url: url.to_owned(), message: format!("{last} (after {ATTEMPTS} tries)") })
    }

    fn get_text(&self, url: &str) -> Result<Option<String>, ArchiveError> {
        match self.get(url)? {
            Got::NotFound => Ok(None),
            Got::Ok(mut response) => response
                .body_mut()
                .with_config()
                .limit(MAX_FILE_BYTES)
                .read_to_string()
                .map(Some)
                .map_err(|e| ArchiveError::Http { url: url.to_owned(), message: e.to_string() }),
        }
    }

    /// Downloads `url` to `path` through `path.part`; false when missing.
    fn download(&self, url: &str, path: &Path, limit: u64) -> Result<bool, ArchiveError> {
        let Got::Ok(mut response) = self.get(url)? else { return Ok(false) };
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(io_err(dir))?;
        }
        let part = part_path(path);
        let result = (|| -> Result<(), ArchiveError> {
            let mut file = fs::File::create(&part).map_err(io_err(&part))?;
            let mut reader = response.body_mut().with_config().limit(limit).reader();
            io::copy(&mut reader, &mut file)
                .map_err(|e| ArchiveError::Http { url: url.to_owned(), message: e.to_string() })?;
            file.sync_all().map_err(io_err(&part))?;
            fs::rename(&part, path).map_err(io_err(path))
        })();
        if result.is_err() {
            let _ = fs::remove_file(&part);
        }
        result.map(|()| true)
    }
}

fn part_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".part");
    path.with_file_name(name)
}

/// Whether `path` exists at `size` bytes (any size when `None`).
fn present(path: &Path, size: Option<u64>) -> bool {
    fs::metadata(path).is_ok_and(|m| m.is_file() && size.is_none_or(|s| m.len() == s))
}

/// Runs `work` over `items`, [`CONCURRENCY`] at a time, keeping the order.
fn parallel<T: Sync, R: Send>(items: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let queue = Mutex::new(items.iter().enumerate().collect::<VecDeque<_>>());
    let results = Mutex::new(Vec::with_capacity(items.len()));
    thread::scope(|scope| {
        for _ in 0..CONCURRENCY.min(items.len().max(1)) {
            scope.spawn(|| {
                loop {
                    let Some((i, item)) = queue.lock().unwrap_or_else(|e| e.into_inner()).pop_front() else { break };
                    let result = work(item);
                    results.lock().unwrap_or_else(|e| e.into_inner()).push((i, result));
                }
            });
        }
    });
    let mut results = results.into_inner().unwrap_or_else(|e| e.into_inner());
    results.sort_by_key(|(i, _)| *i);
    results.into_iter().map(|(_, r)| r).collect()
}

// -- Sources ---------------------------------------------------------------------

/// What one site's fetch did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SiteReport {
    /// Products found in the window, and how many files each.
    pub found: BTreeMap<String, usize>,
    pub downloaded: usize,
    /// Already present at the same size.
    pub skipped: usize,
    /// Bytes downloaded (or, on a dry run, to download).
    pub bytes: u64,
    pub errors: Vec<String>,
}

/// Options for [`Event::fetch`].
#[derive(Debug, Clone, Default)]
pub struct FetchOptions {
    /// List and report, download nothing.
    pub dry_run: bool,
    /// Replaces the event's own product selection.
    pub products: Option<Products>,
    /// Also the sites' Level II volumes ([`Level2Archive`]).
    pub level2: bool,
}

/// A time window, UTC, both ends included.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
}

/// A mirror of the Level III archive.
pub trait ArchiveSource: Sync {
    fn kind(&self) -> SourceKind;

    /// The products `site` has in the window, with their file counts.
    fn probe(&self, site: &str, start: DateTime<Utc>, end: DateTime<Utc>) -> Result<BTreeMap<String, usize>, ArchiveError>;

    /// Brings the window's files of `products` at `site` into `event_dir`.
    fn fetch(
        &self,
        site: &str,
        products: &Products,
        window: Window,
        event_dir: &Path,
        options: &FetchOptions,
        progress: &(dyn Fn(&str) + Sync),
    ) -> Result<SiteReport, ArchiveError>;
}

/// The hours (UTC) a window touches.
fn hours(start: DateTime<Utc>, end: DateTime<Utc>) -> Vec<DateTime<Utc>> {
    let first = Utc
        .with_ymd_and_hms(start.year(), start.month(), start.day(), start.hour(), 0, 0)
        .single()
        .unwrap_or(start);
    let mut out = Vec::new();
    let mut t = first;
    while t <= end {
        out.push(t);
        t += chrono::Duration::hours(1);
    }
    out
}

/// The AWS `unidata-nexrad-level3` bucket.
pub struct AwsLevel3 {
    http: Http,
    base: String,
}

impl Default for AwsLevel3 {
    fn default() -> Self {
        Self::new(AWS_BASE)
    }
}

impl AwsLevel3 {
    pub fn new(base: &str) -> Self {
        AwsLevel3 { http: Http::new(), base: base.trim_end_matches('/').to_owned() }
    }

    /// Every key under `prefix`, following continuation tokens.
    fn list_prefix(&self, prefix: &str, delimiter: Option<&str>) -> Result<S3Page, ArchiveError> {
        let query = ListQuery { prefix, delimiter, start_after: None };
        query.list_all(&self.base, usize::MAX, |url| {
            self.http.get_text(url)?.ok_or_else(|| ArchiveError::Http {
                url: url.to_owned(),
                message: "the bucket listing is missing".into(),
            })
        })
    }

    /// Every product name `site` has in the bucket (any year).
    fn site_products(&self, site: &str) -> Result<Vec<String>, ArchiveError> {
        let site3 = &crate::s3::site3(site);
        let page = self.list_prefix(&format!("{site3}_"), Some("_2"))?;
        Ok(page
            .prefixes
            .iter()
            .filter_map(|p| p.strip_prefix(&format!("{site3}_"))?.strip_suffix("_2").map(str::to_owned))
            .filter(|p| p.len() == 3)
            .collect())
    }

    /// The files of `products` at `site` within the window.
    fn list_window(
        &self,
        site: &str,
        products: &[String],
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> Result<Vec<ArchiveFile>, ArchiveError> {
        let site3 = &crate::s3::site3(site);
        let jobs: Vec<String> = products
            .iter()
            .flat_map(|p| hours(start, end).into_iter().map(move |h| format!("{site3}_{p}_{}", h.format("%Y_%m_%d_%H"))))
            .collect();
        let pages = parallel(&jobs, |prefix| self.list_prefix(prefix, None));
        let mut files = Vec::new();
        for page in pages {
            for S3Object { key, size_bytes: size, .. } in page?.keys {
                if let Some(f) = ArchiveFile::from_aws_key(&key, site, Some(size))
                    && f.time >= start
                    && f.time <= end
                {
                    files.push(f);
                }
            }
        }
        files.sort();
        files.dedup();
        Ok(files)
    }
}

fn counts(files: &[ArchiveFile]) -> BTreeMap<String, usize> {
    let mut out = BTreeMap::new();
    for f in files {
        *out.entry(f.product.clone()).or_insert(0) += 1;
    }
    out
}

impl ArchiveSource for AwsLevel3 {
    fn kind(&self) -> SourceKind {
        SourceKind::Aws
    }

    fn probe(&self, site: &str, start: DateTime<Utc>, end: DateTime<Utc>) -> Result<BTreeMap<String, usize>, ArchiveError> {
        let products = self.site_products(site)?;
        Ok(counts(&self.list_window(site, &products, start, end)?))
    }

    fn fetch(
        &self,
        site: &str,
        products: &Products,
        window: Window,
        event_dir: &Path,
        options: &FetchOptions,
        progress: &(dyn Fn(&str) + Sync),
    ) -> Result<SiteReport, ArchiveError> {
        let Window { start, end } = window;
        let candidates = match products {
            Products::Showcase => showcase_candidates(),
            Products::All => self.site_products(site)?,
            Products::List(list) => list.clone(),
        };
        progress(&format!("{site}: listing {} products over {} h", candidates.len(), hours(start, end).len()));
        let mut files = self.list_window(site, &candidates, start, end)?;
        if *products == Products::Showcase {
            let available: BTreeSet<String> = files.iter().map(|f| f.product.clone()).collect();
            let chosen: BTreeSet<String> = select_showcase(&available).into_iter().collect();
            files.retain(|f| chosen.contains(&f.product));
        }
        let mut report = SiteReport { found: counts(&files), ..Default::default() };
        let (have, need): (Vec<&ArchiveFile>, Vec<&ArchiveFile>) =
            files.iter().partition(|f| present(&event_dir.join(f.rel_path()), f.size));
        report.skipped = have.len();
        let total = need.len();
        progress(&format!("{site}: {} files, {} present, {} to download", files.len(), have.len(), total));
        if options.dry_run {
            report.bytes = need.iter().filter_map(|f| f.size).sum();
            return Ok(report);
        }
        let done = Mutex::new(0usize);
        let results = parallel(&need, |f| {
            let url = format!("{}/{}", self.base, f.key);
            let result = self.http.download(&url, &event_dir.join(f.rel_path()), MAX_FILE_BYTES);
            let mut n = done.lock().unwrap_or_else(|e| e.into_inner());
            *n += 1;
            if n.is_multiple_of(50) || *n == total {
                progress(&format!("{site}: {n}/{total} downloaded"));
            }
            result.map(|found| (found, f.size.unwrap_or(0)))
        });
        for (f, result) in need.iter().zip(results) {
            match result {
                Ok((true, size)) => {
                    report.downloaded += 1;
                    report.bytes += size;
                }
                Ok((false, _)) => report.errors.push(format!("{}: gone from the bucket", f.key)),
                Err(e) => report.errors.push(e.to_string()),
            }
        }
        Ok(report)
    }
}

/// The Level II bucket `unidata-nexrad-level2`, by site and UTC day (see
/// [`crate::level2`]).
pub struct Level2Archive {
    http: Http,
    base: String,
}

impl Default for Level2Archive {
    fn default() -> Self {
        Self::new(LEVEL2_BASE)
    }
}

impl Level2Archive {
    pub fn new(base: &str) -> Self {
        Level2Archive { http: Http::new(), base: base.trim_end_matches('/').to_owned() }
    }

    /// `site`'s volumes that started in the window, or up to
    /// [`LEVEL2_LEAD_MINUTES`] before it, oldest first.
    pub fn list(&self, site: &str, window: Window) -> Result<Vec<Level2Key>, ArchiveError> {
        let first = window.start - chrono::Duration::minutes(LEVEL2_LEAD_MINUTES);
        let mut days = Vec::new();
        let mut day = first.date_naive();
        while day <= window.end.date_naive() {
            days.push(Utc.from_utc_datetime(&day.and_hms_opt(0, 0, 0).expect("midnight")));
            day = day.succ_opt().expect("a next day");
        }
        let mut keys = Vec::new();
        for day in days {
            let prefix = day_prefix(site, day);
            let page = ListQuery { prefix: &prefix, ..Default::default() }.list_all(&self.base, usize::MAX, |url| {
                self.http.get_text(url)?.ok_or_else(|| ArchiveError::Http {
                    url: url.to_owned(),
                    message: "the bucket listing is missing".into(),
                })
            })?;
            keys.extend(
                page.keys
                    .iter()
                    .filter_map(|o| Level2Key::parse(&o.key, o.size_bytes))
                    .filter(|k| k.site.eq_ignore_ascii_case(site) && k.time >= first && k.time <= window.end),
            );
        }
        keys.sort_by_key(|k| k.time);
        keys.dedup();
        Ok(keys)
    }

    /// Brings the window's volumes of `site` into `<event_dir>/<SITE>/L2/`.
    pub fn fetch(
        &self,
        site: &str,
        window: Window,
        event_dir: &Path,
        options: &FetchOptions,
        progress: &(dyn Fn(&str) + Sync),
    ) -> Result<SiteReport, ArchiveError> {
        let keys = self.list(site, window)?;
        let path = |k: &Level2Key| level2_path(event_dir, site, k);
        let mut report = SiteReport { found: [(LEVEL2_DIR.to_owned(), keys.len())].into(), ..Default::default() };
        let (have, need): (Vec<&Level2Key>, Vec<&Level2Key>) =
            keys.iter().partition(|k| present(&path(k), Some(k.size_bytes)));
        report.skipped = have.len();
        let total = need.len();
        let mb = need.iter().map(|k| k.size_bytes).sum::<u64>() as f64 / 1e6;
        progress(&format!("{site}: {} Level II volumes, {} present, {total} to download ({mb:.0} MB)", keys.len(), have.len()));
        if options.dry_run {
            report.bytes = need.iter().map(|k| k.size_bytes).sum();
            return Ok(report);
        }
        let done = Mutex::new(0usize);
        let results = parallel(&need, |k| {
            let result = self.http.download(&format!("{}/{}", self.base, k.key), &path(k), MAX_VOLUME_BYTES);
            let mut n = done.lock().unwrap_or_else(|e| e.into_inner());
            *n += 1;
            if n.is_multiple_of(5) || *n == total {
                progress(&format!("{site}: {n}/{total} Level II volumes downloaded"));
            }
            result
        });
        for (k, result) in need.iter().zip(results) {
            match result {
                Ok(true) => {
                    report.downloaded += 1;
                    report.bytes += k.size_bytes;
                }
                Ok(false) => report.errors.push(format!("{}: gone from the bucket", k.key)),
                Err(e) => report.errors.push(e.to_string()),
            }
        }
        Ok(report)
    }
}

/// Where a volume is kept: `<event_dir>/<SITE>/L2/<name>`, the key's last
/// part (`KTBW20220928_190142_V06`).
pub fn level2_path(event_dir: &Path, site: &str, key: &Level2Key) -> PathBuf {
    let name = key.key.rsplit('/').next().unwrap_or(&key.key);
    event_dir.join(site.to_ascii_uppercase()).join(LEVEL2_DIR).join(name)
}

/// The Level II volumes on disk at `site` in an event: (path, key), oldest
/// first. A partial download (`.part`) isn't one.
pub fn level2_on_disk(event_dir: &Path, site: &str) -> Vec<(PathBuf, Level2Key)> {
    let dir = event_dir.join(site.to_ascii_uppercase()).join(LEVEL2_DIR);
    let Ok(files) = fs::read_dir(&dir) else { return Vec::new() };
    let mut out: Vec<(PathBuf, Level2Key)> = files
        .flatten()
        .filter_map(|f| {
            let name = f.file_name().to_string_lossy().into_owned();
            let size = f.metadata().ok().filter(|m| m.is_file())?.len();
            let key = Level2Key::parse(&name, size).filter(|k| k.site.eq_ignore_ascii_case(site))?;
            Some((f.path(), key))
        })
        .collect();
    out.sort_by_key(|(_, k)| k.time);
    out
}

/// GCP `gcp-public-data-nexrad-l3`: one `.tar.Z` per site and day.
pub struct GcpDailyTar {
    http: Http,
    /// Where tarballs are kept while extracting (`<root>/.downloads`).
    downloads: PathBuf,
}

impl GcpDailyTar {
    pub fn new(downloads: impl Into<PathBuf>) -> Self {
        GcpDailyTar { http: Http::new(), downloads: downloads.into() }
    }

    /// The day's archive object and its size, if the bucket has one.
    fn day_object(&self, site: &str, day: NaiveDate) -> Result<Option<(String, u64)>, ArchiveError> {
        let prefix = format!("{}/{site}/", day.format("%Y/%m/%d"));
        let url = format!("{GCP_LIST_URL}?prefix={}", query_encode(&prefix));
        let Some(text) = self.http.get_text(&url)? else { return Ok(None) };
        let listing: Value = serde_json::from_str(&text)
            .map_err(|e| ArchiveError::Http { url: url.clone(), message: format!("bad listing: {e}") })?;
        Ok(listing["items"].as_array().into_iter().flatten().find_map(|item| {
            let name = item["name"].as_str()?;
            let size = item["size"].as_str()?.parse().ok()?;
            name.ends_with(".tar.Z").then(|| (name.to_owned(), size))
        }))
    }

    fn days(start: DateTime<Utc>, end: DateTime<Utc>) -> Vec<NaiveDate> {
        let mut out = Vec::new();
        let mut d = start.date_naive();
        while d <= end.date_naive() {
            out.push(d);
            d = d.succ_opt().unwrap_or(d);
            if out.last() == Some(&d) {
                break;
            }
        }
        out
    }

    /// Downloads the day's archive unless it is already complete.
    fn tarball(&self, name: &str, size: u64, progress: &(dyn Fn(&str) + Sync)) -> Result<PathBuf, ArchiveError> {
        let path = self.downloads.join(name.replace('/', "_"));
        if present(&path, Some(size)) {
            progress(&format!("{name}: already downloaded"));
            return Ok(path);
        }
        progress(&format!("{name}: downloading {} MB", size / 1_000_000));
        let url = format!("{GCP_BUCKET_URL}/{name}");
        if !self.http.download(&url, &path, size + 1)? {
            return Err(ArchiveError::Http { url, message: "gone from the bucket".into() });
        }
        Ok(path)
    }
}

/// What [`extract_tar_z`] kept.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Extracted {
    /// Every kept member, written or already present.
    pub files: Vec<ArchiveFile>,
    pub written: usize,
    pub bytes: u64,
}

/// Streams the `.tar.Z` at `path` through `gzip -dc` and writes the members
/// of `site` within the window whose product `wanted` accepts into
/// `event_dir`. Members already present at their size are left alone.
pub fn extract_tar_z(
    path: &Path,
    site: &str,
    wanted: &dyn Fn(&str) -> bool,
    start: DateTime<Utc>,
    end: DateTime<Utc>,
    event_dir: &Path,
) -> Result<Extracted, ArchiveError> {
    let mut child = Command::new("gzip")
        .arg("-dc")
        .arg(path)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| ArchiveError::Tool(format!("gzip -dc {}: {e}", path.display())))?;
    let stdout = child.stdout.take().expect("piped stdout");
    let mut out = Extracted::default();
    let walk = (|| -> Result<(), ArchiveError> {
        let mut archive = tar::Archive::new(stdout);
        for entry in archive.entries().map_err(io_err(path))? {
            let mut entry = entry.map_err(io_err(path))?;
            let name = entry.path().map_err(io_err(path))?.to_string_lossy().into_owned();
            let Some(mut file) = ArchiveFile::from_gcp_member(&name, site) else { continue };
            if file.time < start || file.time > end || !wanted(&file.product) {
                continue;
            }
            let size = entry.size();
            file.size = Some(size);
            let dest = event_dir.join(file.rel_path());
            if !present(&dest, Some(size)) {
                if let Some(dir) = dest.parent() {
                    fs::create_dir_all(dir).map_err(io_err(dir))?;
                }
                let mut bytes = Vec::with_capacity(size as usize);
                entry.read_to_end(&mut bytes).map_err(io_err(path))?;
                let part = part_path(&dest);
                fs::File::create(&part).and_then(|mut f| f.write_all(&bytes)).map_err(io_err(&part))?;
                fs::rename(&part, &dest).map_err(io_err(&dest))?;
                out.written += 1;
                out.bytes += size;
            }
            out.files.push(file);
        }
        Ok(())
    })();
    // Stop gzip if the walk ended early; its status matters only when the
    // walk itself succeeded.
    if walk.is_err() {
        let _ = child.kill();
    }
    let mut stderr = String::new();
    if let Some(mut e) = child.stderr.take() {
        let _ = e.read_to_string(&mut stderr);
    }
    let status = child.wait().map_err(|e| ArchiveError::Tool(format!("gzip: {e}")))?;
    walk?;
    if !status.success() {
        return Err(ArchiveError::Tool(format!("gzip -dc {}: {}", path.display(), stderr.trim())));
    }
    out.files.sort();
    Ok(out)
}

impl ArchiveSource for GcpDailyTar {
    fn kind(&self) -> SourceKind {
        SourceKind::Gcp
    }

    /// Needs each day's whole archive: downloads it (or reuses it).
    fn probe(&self, site: &str, start: DateTime<Utc>, end: DateTime<Utc>) -> Result<BTreeMap<String, usize>, ArchiveError> {
        let scratch = self.downloads.join("probe");
        let mut found = BTreeMap::new();
        for day in Self::days(start, end) {
            let Some((name, size)) = self.day_object(site, day)? else { continue };
            let tar = self.tarball(&name, size, &|_| {})?;
            // Count without keeping: extract nothing, list everything.
            let mut child = Command::new("gzip")
                .arg("-dc")
                .arg(&tar)
                .stdout(Stdio::piped())
                .spawn()
                .map_err(|e| ArchiveError::Tool(format!("gzip: {e}")))?;
            let mut archive = tar::Archive::new(child.stdout.take().expect("piped stdout"));
            for entry in archive.entries().map_err(io_err(&tar))? {
                let entry = entry.map_err(io_err(&tar))?;
                let name = entry.path().map_err(io_err(&tar))?.to_string_lossy().into_owned();
                if let Some(f) = ArchiveFile::from_gcp_member(&name, site)
                    && f.time >= start
                    && f.time <= end
                {
                    *found.entry(f.product).or_insert(0) += 1;
                }
            }
            let _ = child.wait();
        }
        let _ = fs::remove_dir(scratch);
        Ok(found)
    }

    fn fetch(
        &self,
        site: &str,
        products: &Products,
        window: Window,
        event_dir: &Path,
        options: &FetchOptions,
        progress: &(dyn Fn(&str) + Sync),
    ) -> Result<SiteReport, ArchiveError> {
        let Window { start, end } = window;
        let candidates: BTreeSet<String> = match products {
            Products::Showcase => showcase_candidates().into_iter().collect(),
            Products::All => BTreeSet::new(),
            Products::List(list) => list.iter().cloned().collect(),
        };
        let all = *products == Products::All;
        let wanted = |p: &str| all || candidates.contains(p);
        let mut report = SiteReport::default();
        for day in Self::days(start, end) {
            let Some((name, size)) = self.day_object(site, day)? else {
                report.errors.push(format!("{site} {day}: no archive in the GCP bucket"));
                continue;
            };
            if options.dry_run {
                let have = present(&self.downloads.join(name.replace('/', "_")), Some(size));
                progress(&format!("{name}: {} MB{}", size / 1_000_000, if have { ", already downloaded" } else { "" }));
                if !have {
                    report.bytes += size;
                }
                continue;
            }
            let tar = self.tarball(&name, size, progress)?;
            progress(&format!("{name}: extracting {site} {start} – {end}"));
            let extracted = extract_tar_z(&tar, site, &wanted, start, end, event_dir)?;
            report.downloaded += extracted.written;
            report.skipped += extracted.files.len() - extracted.written;
            report.bytes += extracted.bytes;
            for (product, n) in counts(&extracted.files) {
                *report.found.entry(product).or_insert(0) += n;
            }
        }
        Ok(report)
    }
}

// -- Events on disk ---------------------------------------------------------------

/// What one event's fetch did, by site.
#[derive(Debug, Default)]
pub struct EventReport {
    pub sites: BTreeMap<String, SiteReport>,
    /// The Level II volumes' fetch, by site (with `--level2`).
    pub level2: BTreeMap<String, SiteReport>,
}

impl Event {
    /// The event's directory: `<root>/<slug>`.
    pub fn dir(&self, root: &Path) -> PathBuf {
        root.join(&self.slug)
    }

    /// Fetches every site into `<root>/<slug>`, from the source the date
    /// calls for, then rewrites `event.json` (not on a dry run).
    pub fn fetch(
        &self,
        root: &Path,
        options: &FetchOptions,
        progress: &(dyn Fn(&str) + Sync),
    ) -> Result<EventReport, ArchiveError> {
        let dir = self.dir(root);
        let products = options.products.clone().unwrap_or_else(|| self.products.clone());
        let source: Box<dyn ArchiveSource> = match self.source() {
            SourceKind::Aws => Box::new(AwsLevel3::default()),
            SourceKind::Gcp => Box::new(GcpDailyTar::new(root.join(DOWNLOADS_DIR))),
        };
        let mut report = EventReport::default();
        for site in &self.sites {
            let window = Window { start: self.start, end: self.end };
            let site_report = source.fetch(site, &products, window, &dir, options, progress)?;
            report.sites.insert(site.clone(), site_report);
        }
        if options.level2 {
            let level2 = Level2Archive::default();
            for site in &self.sites {
                let window = Window { start: self.start, end: self.end };
                report.level2.insert(site.clone(), level2.fetch(site, window, &dir, options, progress)?);
            }
        }
        if !options.dry_run {
            write_event_json(self, &dir, source.kind(), &report)?;
        }
        Ok(report)
    }
}

/// Files on disk by site, then product: (archive time, size), oldest first.
pub type DiskFiles = BTreeMap<String, BTreeMap<String, Vec<(DateTime<Utc>, u64)>>>;

/// The files on disk under `<event_dir>/<SITE>/<PRODUCT>/`, by site and
/// product, oldest first.
pub fn files_on_disk(event_dir: &Path) -> DiskFiles {
    let mut out = DiskFiles::new();
    let Ok(sites) = fs::read_dir(event_dir) else { return out };
    for site in sites.flatten().filter(|e| e.path().is_dir()) {
        let Ok(products) = fs::read_dir(site.path()) else { continue };
        for product in products.flatten().filter(|e| e.path().is_dir()) {
            let Ok(files) = fs::read_dir(product.path()) else { continue };
            for file in files.flatten() {
                let name = file.file_name().to_string_lossy().into_owned();
                let Some(ArchiveName { site: s, product: p, time: t }) = ArchiveName::parse(&name) else { continue };
                let size = file.metadata().map(|m| m.len()).unwrap_or(0);
                out.entry(s).or_default().entry(p).or_default().push((t, size));
            }
        }
    }
    for products in out.values_mut() {
        for files in products.values_mut() {
            files.sort();
        }
    }
    out
}

/// Writes `event.json`: the event, its source, and per site and product the
/// files found in the window (`found`) and on disk (`count`, `bytes`,
/// `first`, `last`).
pub fn write_event_json(event: &Event, dir: &Path, source: SourceKind, report: &EventReport) -> Result<(), ArchiveError> {
    fs::create_dir_all(dir).map_err(io_err(dir))?;
    let previous: Value = fs::read_to_string(dir.join(EVENT_JSON))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or(Value::Null);
    let on_disk = files_on_disk(dir);
    let rfc = |t: DateTime<Utc>| t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let mut sites = serde_json::Map::new();
    for site in &event.sites {
        let found = report.sites.get(site).map(|r| &r.found);
        let disk = on_disk.get(site);
        let names: BTreeSet<&String> = found.into_iter().flat_map(|f| f.keys()).chain(disk.into_iter().flat_map(|d| d.keys())).collect();
        let mut products = serde_json::Map::new();
        for name in names {
            let files = disk.and_then(|d| d.get(name)).map(Vec::as_slice).unwrap_or(&[]);
            // A product not listed this time keeps what was found before.
            let found = found
                .and_then(|f| f.get(name).copied())
                .or_else(|| previous["sites"][site]["products"][name]["found"].as_u64().map(|n| n as usize))
                .unwrap_or(files.len());
            products.insert(
                name.clone(),
                json!({
                    "found": found,
                    "count": files.len(),
                    "bytes": files.iter().map(|(_, s)| s).sum::<u64>(),
                    "first": files.first().map(|(t, _)| rfc(*t)),
                    "last": files.last().map(|(t, _)| rfc(*t)),
                }),
            );
        }
        sites.insert(site.clone(), json!({ "products": products }));
    }
    // The Level II volumes on disk, by site (none without `--level2`).
    let mut level2 = serde_json::Map::new();
    for site in &event.sites {
        let volumes = level2_on_disk(dir, site);
        if let (Some((_, first)), Some((_, last))) = (volumes.first(), volumes.last()) {
            level2.insert(
                site.clone(),
                json!({
                    "count": volumes.len(),
                    "bytes": volumes.iter().map(|(_, k)| k.size_bytes).sum::<u64>(),
                    "first": rfc(first.time),
                    "last": rfc(last.time),
                }),
            );
        }
    }
    // `sites` is the list the replay reads; the counts are by site under
    // `products_by_site`.
    let doc = json!({
        "slug": event.slug,
        "title": event.title,
        "sites": event.sites,
        "start": rfc(event.start),
        "end": rfc(event.end),
        "focus": rfc(event.focus_or_middle()),
        "source": source.name(),
        "fetched": rfc(Utc::now()),
        "products_by_site": Value::Object(sites),
        "level2_by_site": Value::Object(level2),
    });
    let path = dir.join(EVENT_JSON);
    let text = serde_json::to_string_pretty(&doc).map_err(|e| ArchiveError::Config(e.to_string()))? + "\n";
    let part = part_path(&path);
    fs::write(&part, text).map_err(io_err(&part))?;
    fs::rename(&part, &path).map_err(io_err(&path))
}

/// An event's downloaded and missing file counts, from `event.json` and the
/// disk.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EventStatus {
    pub fetched: bool,
    pub present: usize,
    pub missing: usize,
    pub bytes: u64,
}

impl Event {
    /// The event's downloaded and missing file counts under `root`.
    pub fn status(&self, root: &Path) -> EventStatus {
        let dir = self.dir(root);
        let json: Value = fs::read_to_string(dir.join(EVENT_JSON))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or(Value::Null);
        let disk = files_on_disk(&dir);
        let mut status = EventStatus { fetched: !json.is_null(), ..Default::default() };
        for site in &self.sites {
            let on_disk = disk.get(site);
            status.present += on_disk.map_or(0, |d| d.values().map(Vec::len).sum());
            status.bytes += on_disk.map_or(0, |d| d.values().flatten().map(|(_, s)| s).sum());
            if let Some(products) = json["products_by_site"][site]["products"].as_object() {
                for (name, p) in products {
                    let found = p["found"].as_u64().unwrap_or(0) as usize;
                    let have = on_disk.and_then(|d| d.get(name)).map_or(0, Vec::len);
                    status.missing += found.saturating_sub(have);
                }
            }
        }
        status
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> DateTime<Utc> {
        parse_time(s).unwrap()
    }

    const TINY_TAR_Z: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/archive/ktlx_tiny.tar.Z");

    #[test]
    fn events_toml() {
        let events = Event::parse_all(
            r#"
            [[event]]
            slug = "ian-2022"
            title = "Hurricane Ian landfall"
            sites = ["KTBW"]
            start = "2022-09-28T15:00Z"
            end = "2022-09-28T21:00Z"
            products = "showcase"
            focus = "2022-09-28T19:05Z"

            [[event]]
            slug = "moore-2013"
            sites = ["ktlx"]
            start = "2013-05-20T19:50Z"
            end = "2013-05-20T20:40Z"
            products = ["N0Q", "n0u"]
            "#,
        )
        .unwrap();
        assert_eq!(events.len(), 2);
        let ian = &events[0];
        assert_eq!((ian.slug.as_str(), ian.title.as_str()), ("ian-2022", "Hurricane Ian landfall"));
        assert_eq!((ian.start, ian.end, ian.focus), (at("2022-09-28T15:00Z"), at("2022-09-28T21:00Z"), Some(at("2022-09-28T19:05Z"))));
        assert_eq!((ian.products.clone(), ian.source()), (Products::Showcase, SourceKind::Aws));
        let moore = &events[1];
        assert_eq!(moore.sites, ["KTLX"]);
        assert_eq!(moore.title, "moore-2013");
        assert_eq!(moore.products, Products::List(vec!["N0Q".into(), "N0U".into()]));
        assert_eq!(moore.source(), SourceKind::Gcp, "before the AWS bucket starts");
        assert_eq!(moore.focus_or_middle(), at("2013-05-20T20:15Z"));

        for bad in [
            "[[event]]\nslug='x'\nsites=['KTBW']\nstart='2022-01-01T00:00Z'",
            "[[event]]\nslug='x'\nsites=['KTBW']\nstart='2022-01-01T01:00Z'\nend='2022-01-01T00:00Z'",
            "[[event]]\nslug='x y'\nsites=['KTBW']\nstart='2022-01-01T00:00Z'\nend='2022-01-01T01:00Z'",
            "[[event]]\nslug='x'\nsites=['TBW']\nstart='2022-01-01T00:00Z'\nend='2022-01-01T01:00Z'",
            "[[event]]\nslug='x'\nsites=['KTBW']\nstart='2022-01-01T00:00Z'\nend='2022-01-01T01:00Z'\nproducts='nope!'",
        ] {
            assert!(Event::parse_all(bad).is_err(), "{bad}");
        }
        assert_eq!(Products::parse("N0B, n0g").unwrap(), Products::List(vec!["N0B".into(), "N0G".into()]));
        assert_eq!(Products::parse("ALL").unwrap(), Products::All);
    }

    #[test]
    fn shots_toml() {
        let shots = Shot::parse_all(
            r#"
            [[shot]]
            name = "eye"
            product = "N0B"
            at = "2022-09-28T19:05Z"
            size = "1920x1080"
            zoom = 2.5
            center-km = [-60, -110]
            annotations = false

            [[shot]]
            name = "velocity"
            product = "N0G"
            frames = 12
            "#,
        )
        .unwrap();
        assert_eq!(
            shots[0],
            Shot {
                name: "eye".into(),
                product: Some("N0B".into()),
                at: Some(at("2022-09-28T19:05Z")),
                size: Some(ImageSize { width_px: 1920, height_px: 1080 }),
                zoom: Some(2.5),
                center: Some(Point { x_km: -60.0, y_km: -110.0 }),
                annotations: Some(false),
                ..Default::default()
            }
        );
        assert_eq!((shots[1].frames, shots[1].size), (Some(12), None));
        assert!(Shot::parse_all("[[shot]]\nname='x'\nsize='big'").is_err());
        assert!(Shot::parse_all("[[shot]]\nname='x'\ncenter-km=[1]").is_err());
        assert!(Shot::parse_all("[[shot]]\nproduct='N0B'").is_err(), "no name");
    }

    #[test]
    fn keys_and_file_names() {
        let f = ArchiveFile::from_aws_key("TBW_N0B_2022_09_28_19_01_42", "KTBW", Some(385624)).unwrap();
        assert_eq!((f.site.as_str(), f.product.as_str(), f.time), ("KTBW", "N0B", at("2022-09-28T19:01:42Z")));
        assert_eq!(f.file_name(), "KTBW_N0B_20220928_190142.l3");
        assert_eq!(f.rel_path(), PathBuf::from("KTBW/N0B/KTBW_N0B_20220928_190142.l3"));
        assert_eq!(
            ArchiveName::parse(&f.file_name()),
            Some(ArchiveName { site: "KTBW".into(), product: "N0B".into(), time: f.time })
        );
        assert!(ArchiveFile::from_aws_key("TBW_N0B_2022_09_28_19_01_42", "KMLB", None).is_none(), "another site");
        assert!(ArchiveFile::from_aws_key("TBW_N0B_2022_13_28_19_01_42", "KTBW", None).is_none());
        assert!(ArchiveFile::from_aws_key("TBW_N0B_2022_09_28", "KTBW", None).is_none());

        let m = ArchiveFile::from_gcp_member("KOUN_SDUS54_N0QTLX_201305202010", "KTLX").unwrap();
        assert_eq!((m.product.as_str(), m.time), ("N0Q", at("2013-05-20T20:10Z")));
        assert_eq!(m.file_name(), "KTLX_N0Q_20130520_201000.l3");
        assert!(ArchiveFile::from_gcp_member("KOUN_SDUS54_N0QINX_201305202010", "KTLX").is_none());
        assert!(ArchiveFile::from_gcp_member("README", "KTLX").is_none());
    }

    #[test]
    fn showcase_takes_each_era_s_products() {
        let set = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect::<BTreeSet<_>>();
        // 2024: super resolution.
        let modern = select_showcase(&set(&["N0B", "N0Q", "N0G", "N0S", "NCR", "EET", "NET", "DVL", "N1B", "N1U", "XYZ"]));
        assert_eq!(modern, ["N0B", "N0G", "N0S", "N1B", "N1U", "NCR", "EET", "NET", "DVL"]);
        // 2021: the legacy products stand in.
        let older = select_showcase(&set(&["N0Q", "N0U", "N0C", "NVL"]));
        assert_eq!(older, ["N0Q", "N0U", "N0C", "NVL"]);
        assert!(showcase_candidates().contains(&"NTV".to_owned()));
    }

    #[test]
    fn hours_and_days_of_a_window() {
        let h = hours(at("2022-09-28T15:30Z"), at("2022-09-28T17:00Z"));
        assert_eq!(h, [at("2022-09-28T15:00Z"), at("2022-09-28T16:00Z"), at("2022-09-28T17:00Z")]);
        let d = GcpDailyTar::days(at("2024-10-09T22:00Z"), at("2024-10-10T03:00Z"));
        assert_eq!(d.len(), 2);
    }

    #[test]
    fn a_daily_tar_gives_only_the_window_s_wanted_members() {
        // Members: N0Q at 19:45, 20:10, 20:40 and 21:00; N0U at 20:15; GSM at 20:00.
        let dir = tempfile::tempdir().unwrap();
        let wanted = |p: &str| ["N0Q", "N0U"].contains(&p);
        let (start, end) = (at("2013-05-20T19:50Z"), at("2013-05-20T20:40Z"));
        let got = extract_tar_z(Path::new(TINY_TAR_Z), "KTLX", &wanted, start, end, dir.path()).unwrap();
        let names: Vec<String> = got.files.iter().map(ArchiveFile::file_name).collect();
        assert_eq!(names, ["KTLX_N0Q_20130520_201000.l3", "KTLX_N0Q_20130520_204000.l3", "KTLX_N0U_20130520_201500.l3"]);
        assert_eq!(got.written, 3);
        let body = fs::read_to_string(dir.path().join("KTLX/N0Q/KTLX_N0Q_20130520_201000.l3")).unwrap();
        assert_eq!(body, "member KOUN_SDUS54_N0QTLX_201305202010\n");
        // Again: all present.
        let again = extract_tar_z(Path::new(TINY_TAR_Z), "KTLX", &wanted, start, end, dir.path()).unwrap();
        assert_eq!((again.files.len(), again.written), (3, 0));
        // Another site's archive keeps nothing; a broken archive is an error.
        let none = extract_tar_z(Path::new(TINY_TAR_Z), "KINX", &wanted, start, end, dir.path()).unwrap();
        assert!(none.files.is_empty());
        let broken = dir.path().join("broken.tar.Z");
        fs::write(&broken, b"\x1f\x9d\x90garbage").unwrap();
        assert!(extract_tar_z(&broken, "KTLX", &wanted, start, end, dir.path()).is_err());
    }

    #[test]
    fn event_json_counts_what_is_on_disk() {
        let root = tempfile::tempdir().unwrap();
        let event = Event::parse_all(
            "[[event]]\nslug='ian-2022'\ntitle='Ian'\nsites=['KTBW']\nstart='2022-09-28T19:00Z'\nend='2022-09-28T19:10Z'\nproducts='N0B'",
        )
        .unwrap()
        .remove(0);
        let dir = event.dir(root.path());
        fs::create_dir_all(dir.join("KTBW/N0B")).unwrap();
        fs::write(dir.join("KTBW/N0B/KTBW_N0B_20220928_190142.l3"), b"abc").unwrap();
        fs::write(dir.join("KTBW/N0B/KTBW_N0B_20220928_190456.l3"), b"defg").unwrap();
        fs::write(dir.join("KTBW/N0B/notes.txt"), b"ignored").unwrap();
        fs::create_dir_all(dir.join("KTBW/L2")).unwrap();
        fs::write(dir.join("KTBW/L2/KTBW20220928_190822_V06"), b"vol2").unwrap();
        fs::write(dir.join("KTBW/L2/KTBW20220928_190142_V06"), b"vol").unwrap();
        fs::write(dir.join("KTBW/L2/KTBW20220928_191501_V06.part"), b"partial").unwrap();
        let mut report = EventReport::default();
        report.sites.insert("KTBW".into(), SiteReport { found: [("N0B".to_owned(), 3)].into(), ..Default::default() });
        write_event_json(&event, &dir, SourceKind::Aws, &report).unwrap();
        let json: Value = serde_json::from_str(&fs::read_to_string(dir.join(EVENT_JSON)).unwrap()).unwrap();
        assert_eq!(json["sites"], json!(["KTBW"]));
        assert_eq!(json["focus"], "2022-09-28T19:05:00Z");
        let n0b = &json["products_by_site"]["KTBW"]["products"]["N0B"];
        assert_eq!((n0b["found"].as_u64(), n0b["count"].as_u64(), n0b["bytes"].as_u64()), (Some(3), Some(2), Some(7)));
        assert_eq!(n0b["last"], "2022-09-28T19:04:56Z");
        assert_eq!(event.status(root.path()), EventStatus { fetched: true, present: 2, missing: 1, bytes: 7 });
        assert_eq!(
            json["level2_by_site"]["KTBW"],
            json!({ "count": 2, "bytes": 7, "first": "2022-09-28T19:01:42Z", "last": "2022-09-28T19:08:22Z" })
        );
        let volumes = level2_on_disk(&dir, "ktbw");
        assert_eq!(volumes.iter().map(|(p, _)| p.file_name().unwrap().to_owned()).collect::<Vec<_>>(), [
            "KTBW20220928_190142_V06",
            "KTBW20220928_190822_V06"
        ]);
        let key = &volumes[0].1;
        assert_eq!(level2_path(&dir, "KTBW", key), dir.join("KTBW/L2/KTBW20220928_190142_V06"));
    }
}
