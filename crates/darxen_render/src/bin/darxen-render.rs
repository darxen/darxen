//! `darxen-render`: render NEXRAD Level III files to a PNG, or a loop of them
//! to an animated GIF, without a display.
//!
//! ```text
//! darxen-render <level3-file>... [-o out.png|out.gif] [options]
//! darxen-render <directory> [-o out.gif] [options]
//! darxen-render --live SITE [--product PRODUCT] [--frames N] [--cache-dir DIR] [options]
//! darxen-render --archive EVENT_DIR [--site SITE] [--at TIME] [--product PRODUCT] [--frames N]
//!               [--shot NAME] [--cache-dir DIR] [options]
//!
//! options: [--size WxH] [--zoom Z] [--center-km EAST,NORTH] [--overlays-dir DIR]
//!          [--warnings FILE.json | --live-warnings] [--storms] [--no-annotations] [--no-legend] [--sails]
//!          [--time utc|local|both] [--smooth]
//!          [--velocity-units kt|mps|mph]
//!          [--frame-index I] [--delay MS] [--last-delay MS] [--speed X]
//! ```
//!
//! **Inputs.** Several files (shell globs work) or a directory make a loop,
//! ordered by scan time; a directory contributes its most common site and
//! product. `--live KTBW` uses the newest scan(s) from the NWS server
//! (`tgftp.nws.noaa.gov`) through the same on-disk cache the app uses: a scan
//! already cached is not downloaded again, and the server is listed at most
//! once a minute per product. `--frames N` keeps the newest N scans.
//! `--product` takes an RPG directory (`DS.p94r0`) or an alias (`N0Q`,
//! `N0U`, `TR0`, `TZL`, …; default `P94R0`).
//!
//! **Archived events.** `--archive archive/ian-2022` renders from an event
//! fetched by `darxen-archive`, as `--live` would have at `--at` (default:
//! the event's focus): the newest `--frames` scans at or before it, at
//! `--site` (default: the event's first). `--product N0Q` is served from N0B
//! when the event has only that (and N0U from N0G), so either era works.
//! `--live-warnings` asks IEM for the warnings in effect at the loop's
//! times. `--shot NAME` takes the product, time, site, size, zoom, centre,
//! frame count, output and annotations from `[[shot]]` `NAME` in
//! `EVENT_DIR/shots.toml`; options given on the command line win.
//!
//! **Output.** One frame writes a PNG. Several frames write an animated GIF
//! (the default name is `<site>_<product>_<first>-<last>.gif`), each frame
//! shown `--delay` ms (250) and the newest `--last-delay` ms (1500), both
//! divided by `--speed`. `--frame-index I` renders frame I (0 = oldest) of a
//! loop as a PNG instead.
//!
//! **Annotations.** The site, times, product and a colour legend are drawn
//! over each frame as in the app, plus a `7/12` frame label in loops;
//! `--no-annotations` leaves the bare render. `--time local` (and the default
//! `both`) uses this machine's UTC offset at each scan's time. `--sails`
//! ends a loop's SAILS repeats' product lines with `· SAILS`.
//!
//! `--overlays-dir` takes a directory laid out like `app/assets/shapefiles`
//! (rivers, highways, counties, states); whichever layers exist are drawn in
//! the app's styles.
//!
//! **Smoothing.** `--smooth` colours each pixel from the value interpolated
//! between the four nearest bins, as the app's Smooth switch does: echo
//! edges and colour bands become curves, and range folding stays crisp.
//! HCA's classes are drawn as measured.
//!
//! **Warnings.** `--warnings FILE.json` draws the storm-based warnings in
//! effect at each frame's scan time from a saved NWS API alerts response
//! (`api.weather.gov/alerts?…`) or IEM `sbw.geojson`; `--live-warnings`
//! fetches the NWS history for the loop's window (from two hours before its
//! first scan, so warnings issued earlier are included). Outlines are drawn
//! in the app's colours over the map, with its dark casing (the app's faint
//! fill for emphasized warnings is left out).
//!
//! **Storms.** `--storms` (with `--live` or `--archive`) fetches the storm
//! cell products beside the loop (58 STI, 59 HI, 141 MD, 61 TVS) and draws
//! each frame's volume: cells with their past tracks and forecasts, hail
//! markers, mesocyclones and TVSs, as the app does (without the IDs).

use std::{
    path::{Path, PathBuf},
    process::ExitCode,
    sync::Arc,
    time::{Duration, Instant},
};

use clap::{CommandFactory, Parser, ValueEnum};
use darxen_core::{
    animation::{FrameTiming, UniformTiming},
    annotation::{
        self, AnnotationBlock, AnnotationConfig, Corner, LocalZone, TimeDisplay, VelocityUnits,
    },
    radar::{
        self, CutKey, CutKind, RadarMetadata, RadarRaster, SUMMARY_READ_BYTES, classify_cuts, list_frames,
        parse_summary, read_summary,
    },
};
use darxen_fetch::{
    CacheConfig, ProductSpec, RadarCache, SourceId,
    archive::{self, ImageSize, Shot},
    chrono::{DateTime, Local, TimeZone, Utc},
    default_cache_dir,
    remote::{ArchiveRemote, RadarRemote},
    replay::ReplayEvent,
};
use darxen_core::{
    overlay::{MapExtent, RadarProjection},
    storms::{scene_for_volume, Point, StormProduct, StormScene},
    warnings::{self, WARNING_CASING, WarningTimeline},
};
use darxen_render::{
    FrameLines, FrameOptions, LineStyle, MapDetail, Overlay, RenderError, Renderer, StandardLayer, View,
    animation::render_animation, annotate::draw_annotations, encode_png,
    storms::{storm_lines, StormLayers},
};

#[derive(Debug, PartialEq)]
enum Input {
    /// Files, or a single directory.
    Paths(Vec<PathBuf>),
    Live {
        source: SourceId,
        cache_dir: PathBuf,
        frames: usize,
    },
    /// An archived event, as live at `at`.
    Archive {
        event: ReplayEvent,
        source: SourceId,
        at: DateTime<Utc>,
        cache_dir: PathBuf,
        frames: usize,
    },
}

/// Where warning polygons come from.
#[derive(Debug, PartialEq)]
enum WarningInput {
    /// A saved NWS alerts response or IEM `sbw.geojson`.
    File(PathBuf),
    /// The NWS API's history for the loop's window.
    Live,
}

#[derive(Debug)]
struct Args {
    input: Input,
    /// `None`: named after the input (see the module docs).
    output: Option<PathBuf>,
    width: u32,
    height: u32,
    view: View,
    overlays_dir: Option<PathBuf>,
    warnings: Option<WarningInput>,
    /// Draw the storm cell products' detections.
    storms: bool,
    /// `None` with `--no-annotations`.
    annotations: Option<AnnotationConfig>,
    /// Render only this frame of a loop (0 = oldest).
    frame_index: Option<usize>,
    timing: UniformTiming,
    speed: f32,
    /// Draw smoothed (`--smooth`).
    smooth: bool,
}

/// The command line as typed; [`Args::from_cli`] checks how the options
/// combine and fills in a `--shot`'s presets.
#[derive(Debug, Parser)]
#[command(
    name = "darxen-render",
    version,
    about = "Renders NEXRAD Level III files to a PNG, or a loop of them to an animated GIF",
    after_help = "Darxen is MIT OR Apache-2.0. --licenses prints its licenses and those of the font and crates built into this binary.",
    args_override_self = true
)]
struct Cli {
    /// Level III files (a loop, by scan time), or one directory.
    #[arg(value_name = "LEVEL3-FILE|DIRECTORY")]
    paths: Vec<PathBuf>,
    /// `out.png` or `out.gif` (default: named after the input).
    #[arg(short, long, value_name = "FILE")]
    output: Option<PathBuf>,
    /// Frame size (default 1024x1024).
    #[arg(long, value_name = "WxH", value_parser = parse_size)]
    size: Option<ImageSize>,
    /// 1 fits the range circle to the shorter side.
    #[arg(long, value_name = "Z", value_parser = parse_zoom)]
    zoom: Option<f32>,
    /// The point at the frame centre, km east and north of the radar.
    #[arg(long, value_name = "EAST,NORTH", value_parser = parse_center, allow_hyphen_values = true)]
    center_km: Option<Point>,
    /// A directory laid out like `app/assets/shapefiles`.
    #[arg(long, value_name = "DIR")]
    overlays_dir: Option<PathBuf>,
    /// A saved NWS alerts response or IEM `sbw.geojson`.
    #[arg(long, value_name = "FILE.json", conflicts_with = "live_warnings")]
    warnings: Option<PathBuf>,
    /// The warnings in effect at the loop's times, fetched.
    #[arg(long)]
    live_warnings: bool,
    /// Draws the storm cell products (with --live or --archive).
    #[arg(long)]
    storms: bool,
    /// The newest scans of a site from the NWS server.
    #[arg(long, value_name = "SITE")]
    live: Option<String>,
    /// An event fetched by `darxen-archive`.
    #[arg(long, value_name = "EVENT_DIR")]
    archive: Option<PathBuf>,
    /// With --archive: the time to render as live (default: the event's focus).
    #[arg(long, value_name = "TIME", value_parser = parse_at)]
    at: Option<DateTime<Utc>>,
    /// With --archive (default: the event's first).
    #[arg(long, value_name = "SITE")]
    site: Option<String>,
    /// With --archive: the presets of `[[shot]]` NAME in `EVENT_DIR/shots.toml`.
    #[arg(long, value_name = "NAME")]
    shot: Option<String>,
    /// An RPG directory (`DS.p94r0`) or an alias (`N0Q`, `N0U`, `TZL`, …).
    #[arg(long, value_parser = parse_product)]
    product: Option<ProductSpec>,
    /// The newest N scans (default 1).
    #[arg(long, value_name = "N", value_parser = parse_frames)]
    frames: Option<usize>,
    #[arg(long, value_name = "DIR")]
    cache_dir: Option<PathBuf>,
    /// Leaves out the site, times, product and legend.
    #[arg(long)]
    no_annotations: bool,
    #[arg(long)]
    no_legend: bool,
    /// Marks a loop's SAILS repeats.
    #[arg(long)]
    sails: bool,
    /// The clock times are shown in (default both).
    #[arg(long, value_enum)]
    time: Option<Time>,
    /// Default kt.
    #[arg(long, value_enum)]
    velocity_units: Option<Units>,
    /// Renders frame I of a loop (0 = oldest) as a PNG.
    #[arg(long, value_name = "I")]
    frame_index: Option<usize>,
    /// Each frame's delay (default 250).
    #[arg(long, value_name = "MS")]
    delay: Option<u64>,
    /// The newest frame's delay (default 1500).
    #[arg(long, value_name = "MS")]
    last_delay: Option<u64>,
    /// Divides the delays.
    #[arg(long, value_name = "X", default_value_t = 1.0, value_parser = parse_speed)]
    speed: f32,
    /// Blends between bins, so edges and colour bands are smooth curves.
    #[arg(long)]
    smooth: bool,
    /// Prints the licenses of Darxen, its font and the crates built in, then exits.
    #[arg(long)]
    licenses: bool,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum Time {
    Utc,
    Local,
    Both,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum Units {
    Kt,
    Mps,
    Mph,
}

fn parse_size(v: &str) -> Result<ImageSize, String> {
    let (w, h) = v.split_once(['x', 'X']).ok_or(format!("expected WxH, got {v}"))?;
    Ok(ImageSize {
        width_px: w.parse().map_err(|_| format!("bad width {w}"))?,
        height_px: h.parse().map_err(|_| format!("bad height {h}"))?,
    })
}

fn parse_zoom(v: &str) -> Result<f32, String> {
    let zoom: f32 = v.parse().map_err(|_| format!("bad number {v}"))?;
    if !(zoom.is_finite() && zoom > 0.0) {
        return Err("must be positive".into());
    }
    Ok(zoom)
}

fn parse_center(v: &str) -> Result<Point, String> {
    let (x, y) = v.split_once(',').ok_or(format!("expected EAST,NORTH, got {v}"))?;
    Ok(Point {
        x_km: x.trim().parse().map_err(|_| format!("bad number {x}"))?,
        y_km: y.trim().parse().map_err(|_| format!("bad number {y}"))?,
    })
}

fn parse_at(v: &str) -> Result<DateTime<Utc>, String> {
    archive::parse_time(v).ok_or(format!("bad time {v}, expected like 2022-09-28T19:05Z"))
}

fn parse_product(v: &str) -> Result<ProductSpec, String> {
    ProductSpec::parse(v).map_err(|e| e.to_string())
}

fn parse_frames(v: &str) -> Result<usize, String> {
    v.parse().ok().filter(|&n: &usize| n > 0).ok_or(format!("bad count {v}"))
}

fn parse_speed(v: &str) -> Result<f32, String> {
    v.parse().ok().filter(|s: &f32| s.is_finite() && *s > 0.0).ok_or(format!("bad factor {v}"))
}

/// The usage line, for errors about how the inputs combine.
fn usage() -> String {
    Cli::command().render_usage().to_string()
}

impl Args {
    fn from_cli(cli: Cli) -> Result<Args, String> {
        let Cli {
            paths,
            mut output,
            size: cli_size,
            zoom,
            center_km,
            overlays_dir,
            warnings,
            live_warnings,
            storms,
            live,
            archive,
            mut at,
            site,
            shot,
            mut product,
            mut frames,
            cache_dir,
            no_annotations,
            no_legend,
            sails,
            time,
            velocity_units,
            frame_index,
            delay,
            last_delay,
            speed,
            smooth,
            // Handled in main.
            licenses: _,
        } = cli;
        let mut site = site.map(|s| s.to_ascii_uppercase());
        let mut size = cli_size.unwrap_or(ImageSize { width_px: 1024, height_px: 1024 });
        let mut view = View::default();
        if let Some(zoom) = zoom {
            view.zoom = zoom;
        }
        if let Some(center) = center_km {
            view.center = center;
        }
        let mut annotations = !no_annotations;
        // A shot fills in what the command line left out.
        match (&shot, &archive) {
            (Some(_), None) => return Err("--shot takes its presets from an --archive event".into()),
            (Some(name), Some(dir)) => {
                let shot = Shot::load(dir, name).map_err(|e| e.to_string())?;
                if cli_size.is_none() && let Some(s) = shot.size {
                    size = s;
                }
                if zoom.is_none() && let Some(z) = shot.zoom {
                    view.zoom = z;
                }
                if center_km.is_none() && let Some(center) = shot.center {
                    view.center = center;
                }
                if product.is_none() && let Some(p) = &shot.product {
                    product = Some(ProductSpec::parse(p).map_err(|e| format!("shot {name}: {e}"))?);
                }
                at = at.or(shot.at);
                site = site.or(shot.site);
                frames = frames.or(shot.frames);
                output = output.or(shot.output);
                if shot.annotations == Some(false) {
                    annotations = false;
                }
            }
            (None, _) => {}
        }
        if archive.is_none() && (at.is_some() || site.is_some()) {
            return Err("--at and --site apply to --archive".into());
        }
        let input = match (paths.is_empty(), live, archive) {
            (_, Some(_), Some(_)) => return Err(format!("give --live or --archive, not both\n{}", usage())),
            (false, _, Some(_)) => return Err(format!("give files or --archive, not both\n{}", usage())),
            (true, None, Some(dir)) => {
                let event = ReplayEvent::load(&dir)?;
                let site = site.unwrap_or_else(|| event.sites[0].clone());
                if !event.has_site(&site) {
                    return Err(format!("{site}: not in archive event {} ({})", event.slug, event.sites.join(", ")));
                }
                Input::Archive {
                    source: SourceId::with_product(&site, product.unwrap_or_default()).map_err(|e| e.to_string())?,
                    at: at.unwrap_or(event.focus),
                    cache_dir: cache_dir.unwrap_or_else(default_cache_dir),
                    frames: frames.unwrap_or(1),
                    event,
                }
            }
            (false, Some(_), None) => return Err(format!("give files or --live, not both\n{}", usage())),
            (true, None, None) => return Err(usage()),
            (false, None, None) => {
                if product.is_some() || cache_dir.is_some() || frames.is_some() {
                    return Err("--product, --frames and --cache-dir only apply to --live".into());
                }
                Input::Paths(paths)
            }
            (true, Some(site), None) => Input::Live {
                source: SourceId::with_product(&site, product.unwrap_or_default()).map_err(|e| e.to_string())?,
                cache_dir: cache_dir.unwrap_or_else(default_cache_dir),
                frames: frames.unwrap_or(1),
            },
        };
        if storms && matches!(input, Input::Paths(_)) {
            return Err("--storms needs --live or --archive: the storm products are fetched beside the loop".into());
        }
        let warnings = match (warnings, live_warnings) {
            (Some(file), _) => Some(WarningInput::File(file)),
            (None, true) => Some(WarningInput::Live),
            (None, false) => None,
        };
        let mut config = AnnotationConfig { show_legend: !no_legend, show_sails: sails, ..AnnotationConfig::default() };
        if let Some(time) = time {
            config.time = match time {
                Time::Utc => TimeDisplay::Utc,
                Time::Local => TimeDisplay::Local,
                Time::Both => TimeDisplay::Both,
            };
        }
        if let Some(units) = velocity_units {
            config.velocity_units = match units {
                Units::Kt => VelocityUnits::Knots,
                Units::Mps => VelocityUnits::MetersPerSecond,
                Units::Mph => VelocityUnits::Mph,
            };
        }
        let mut timing = UniformTiming::default();
        if let Some(ms) = delay {
            timing.frame = Duration::from_millis(ms);
        }
        if let Some(ms) = last_delay {
            timing.last_dwell = Duration::from_millis(ms);
        }
        Ok(Args {
            input,
            output,
            width: size.width_px,
            height: size.height_px,
            view,
            overlays_dir,
            warnings,
            storms,
            annotations: annotations.then_some(config),
            frame_index,
            timing,
            speed,
            smooth,
        })
    }
}

/// One frame of the input, by scan time.
#[derive(Debug, Clone)]
struct InputFrame {
    path: PathBuf,
    scan_epoch: i64,
}

/// The input's frames, oldest first, and how to name its output.
struct Resolved {
    frames: Vec<InputFrame>,
    /// `<site>_<product>`, for default output names.
    stem: String,
    /// The live source, whose id replaces the AWIPS-derived one.
    live: Option<SourceId>,
    /// A single file's own name: its PNG goes next to it.
    single_file: Option<PathBuf>,
}

fn resolve(input: &Input) -> Result<Resolved, String> {
    match input {
        Input::Paths(paths) if paths.len() == 1 && paths[0].is_dir() => {
            let dir = &paths[0];
            let listing = list_frames(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            if listing.skipped > 0 {
                eprintln!(
                    "{}: skipped {} files (not Level III, or another site or product)",
                    dir.display(),
                    listing.skipped
                );
            }
            let first = listing
                .frames
                .first()
                .ok_or(format!("{}: no Level III files", dir.display()))?;
            let stem = format!("{}_{}", first.summary.site_id, first.summary.product_code);
            let frames = listing
                .frames
                .iter()
                .map(|f| InputFrame {
                    path: f.path.clone(),
                    scan_epoch: f.summary.volume_scan_epoch,
                })
                .collect();
            Ok(Resolved {
                frames,
                stem,
                live: None,
                single_file: None,
            })
        }
        Input::Paths(paths) => {
            let mut frames = Vec::with_capacity(paths.len());
            let mut stem = String::new();
            for path in paths {
                let bytes =
                    read_head(path).map_err(|e| format!("reading {}: {e}", path.display()))?;
                let summary =
                    parse_summary(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
                if stem.is_empty() {
                    stem = format!("{}_{}", summary.site_id, summary.product_code);
                }
                frames.push(InputFrame {
                    path: path.clone(),
                    scan_epoch: summary.volume_scan_epoch,
                });
            }
            frames.sort_by_key(|f| f.scan_epoch);
            let single_file = (paths.len() == 1).then(|| paths[0].clone());
            Ok(Resolved {
                frames,
                stem,
                live: None,
                single_file,
            })
        }
        Input::Live {
            source,
            cache_dir,
            frames: wanted,
        } => sync_frames(&RadarCache::live(CacheConfig::new(cache_dir)), source, *wanted),
        Input::Archive {
            event,
            source,
            at,
            cache_dir,
            frames: wanted,
        } => {
            let cache = archive_cache(event, *at, cache_dir, *wanted);
            eprintln!("{source}: {} at {}", event.title, at.format("%Y-%m-%d %H:%MZ"));
            sync_frames(&cache, source, *wanted)
        }
    }
}

/// An archived event's cache, as live at `at`: one of its own, so replayed
/// scans stay out of the live one.
fn archive_cache(event: &ReplayEvent, at: DateTime<Utc>, cache_dir: &Path, wanted: usize) -> RadarCache<ArchiveRemote> {
    let config = CacheConfig {
        max_files_per_sync: wanted.max(15),
        ..CacheConfig::new(cache_dir.join("archive").join(&event.slug))
    };
    RadarCache::new(config, ArchiveRemote::new(event.clone())).with_clock(Arc::new(move || at)).forgetting_future()
}

/// The storm scenes of the loop's volumes (and two before), oldest first,
/// with their volume starts: the four storm products synced beside the loop.
fn load_storms(input: &Input, frames: usize) -> Result<Vec<(i64, StormScene)>, String> {
    let wanted = frames + 2;
    let files = match input {
        Input::Paths(_) => return Err("--storms needs --live or --archive".into()),
        Input::Live { source, cache_dir, .. } => {
            storm_files(&RadarCache::nws(CacheConfig::new(cache_dir)), source.site(), wanted)
        }
        Input::Archive { event, source, at, cache_dir, .. } => {
            storm_files(&archive_cache(event, *at, cache_dir, wanted), source.site(), wanted)
        }
    };
    // Each volume's products, decoded.
    let mut volumes: std::collections::BTreeMap<i64, [Option<radar::Level3Product>; 4]> = Default::default();
    for (kind, path) in files {
        let product = std::fs::read(&path)
            .map_err(|e| e.to_string())
            .and_then(|bytes| radar::parse(&bytes).map_err(|e| e.to_string()));
        match product {
            Ok(product) => {
                let Some(volume) = product.description.volume_scan_timestamp() else { continue };
                let slot = StormProduct::ALL.iter().position(|&p| p == kind).unwrap_or(0);
                volumes.entry(volume.timestamp()).or_default()[slot] = Some(product);
            }
            Err(e) => eprintln!("warning: {}: {e}", path.display()),
        }
    }
    let scenes: Vec<(i64, StormScene)> = volumes
        .into_iter()
        .map(|(volume, [sti, hail, meso, tvs])| {
            (volume, StormScene::from_products(sti.as_ref(), hail.as_ref(), meso.as_ref(), tvs.as_ref()))
        })
        .collect();
    eprintln!(
        "storms: {} volumes, {} cells in the newest",
        scenes.len(),
        scenes.last().map_or(0, |(_, s)| s.cells().len())
    );
    Ok(scenes)
}

/// The newest `wanted` files of each storm product at `site`.
fn storm_files<R: RadarRemote>(cache: &RadarCache<R>, site: &str, wanted: usize) -> Vec<(StormProduct, PathBuf)> {
    let mut out = Vec::new();
    for kind in StormProduct::ALL {
        let source = match SourceId::new(site, kind.alias()) {
            Ok(source) => source,
            Err(e) => {
                eprintln!("warning: {e}");
                continue;
            }
        };
        match cache.sync(&source, wanted) {
            Ok(report) => {
                for e in &report.errors {
                    eprintln!("warning: {source}: {e}");
                }
                out.extend(report.frames.into_iter().map(|f| (kind, f.path)));
            }
            Err(e) => eprintln!("warning: {source}: {e}"),
        }
    }
    out
}

/// The newest `wanted` scans of `source` through `cache`.
fn sync_frames<R: RadarRemote>(cache: &RadarCache<R>, source: &SourceId, wanted: usize) -> Result<Resolved, String> {
    let report = cache.sync(source, wanted).map_err(|e| format!("{source}: {e}"))?;
    for e in &report.errors {
        eprintln!("warning: {source}: {e}");
    }
    let newest = report.frames.last().ok_or(format!("{source}: no frames"))?;
    eprintln!(
        "{source}: newest scan {} {}",
        newest.scan_time.format("%Y-%m-%d %H:%M:%SZ"),
        match (report.listed, report.downloaded) {
            (_, 0) if !report.errors.is_empty() => "from the cache (server unreachable)",
            (false, _) => "from the cache (checked under a minute ago)",
            (true, 0) => "from the cache (still the newest)",
            (true, _) => "downloaded",
        }
    );
    if report.frames.len() < wanted {
        eprintln!("warning: {source}: {} of {wanted} frames available", report.frames.len());
    }
    let frames = report
        .frames
        .iter()
        .map(|f| InputFrame {
            path: f.path.clone(),
            scan_epoch: f.scan_time.timestamp(),
        })
        .collect();
    let stem = format!("{}_{}", source.site(), source.product().name());
    Ok(Resolved {
        frames,
        stem,
        live: Some(source.clone()),
        single_file: None,
    })
}

fn read_head(path: &Path) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    let mut head = Vec::with_capacity(SUMMARY_READ_BYTES);
    std::fs::File::open(path)?
        .take(SUMMARY_READ_BYTES as u64)
        .read_to_end(&mut head)?;
    Ok(head)
}

fn load_raster(path: &Path) -> Result<RadarRaster, RenderError> {
    let bytes = {
        let _span = darxen_perf::span("decode", "read");
        std::fs::read(path).map_err(|e| RenderError::Encode(format!("reading {}: {e}", path.display())))?
    };
    let product = {
        let _span = darxen_perf::span("decode", "parse").with("bytes", bytes.len());
        radar::parse(&bytes).map_err(|e| RenderError::Encode(format!("decoding {}: {e}", path.display())))?
    };
    let _span = darxen_perf::span("decode", "raster");
    Ok(RadarRaster::from_product(&product)?)
}

fn stamp(epoch: i64) -> String {
    DateTime::<Utc>::from_timestamp(epoch, 0)
        .unwrap_or_default()
        .format("%Y%m%dT%H%M%SZ")
        .to_string()
}

/// Whether `path` names a PNG.
fn is_png(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("png"))
}

fn run(args: Args) -> Result<(), String> {
    let started = Instant::now();
    let mut resolved = resolve(&args.input)?;
    if let Some(i) = args.frame_index {
        let count = resolved.frames.len();
        let frame = resolved.frames.get(i).cloned().ok_or(format!(
            "--frame-index {i}: only {count} frames (0–{})",
            count - 1
        ))?;
        resolved.frames = vec![frame];
    }
    let frames = &resolved.frames;
    let (first, last) = (frames[0].scan_epoch, frames[frames.len() - 1].scan_epoch);

    let animate = match &args.output {
        Some(path) if is_png(path) && frames.len() > 1 => {
            return Err(format!(
                "{} frames cannot go in a PNG: write a .gif, or pick one with --frame-index",
                frames.len()
            ));
        }
        Some(path) => !is_png(path),
        None => frames.len() > 1,
    };
    let output = args
        .output
        .clone()
        .unwrap_or_else(|| match (&resolved.single_file, animate) {
            (Some(file), false) => file.with_extension("png"),
            (_, false) => PathBuf::from(format!("{}_{}.png", resolved.stem, stamp(last))),
            (_, true) => PathBuf::from(format!(
                "{}_{}-{}.gif",
                resolved.stem,
                stamp(first),
                stamp(last)
            )),
        });

    let layers = match &args.overlays_dir {
        Some(dir) => StandardLayer::load_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?,
        None => Vec::new(),
    };
    if let Some(dir) = &args.overlays_dir
        && layers.is_empty()
    {
        eprintln!("warning: no map layers found in {}", dir.display());
    }
    let overlays: Vec<_> = layers
        .iter()
        .map(|l| Overlay {
            layer: &l.layer,
            style: l.style,
        })
        .collect();
    let timeline = match &args.warnings {
        None => None,
        Some(input) => Some(load_warnings(input, first, last, matches!(args.input, Input::Archive { .. }))?),
    };
    let scenes = if args.storms { load_storms(&args.input, frames.len())? } else { Vec::new() };
    let volumes: Vec<i64> = scenes.iter().map(|(v, _)| *v).collect();
    let (width, height, view) = (args.width, args.height, args.view);
    // A frame's lines (warnings, then storms above them), and how many
    // warnings they hold.
    let frame_lines = |raster: &RadarRaster| {
        let mut lines = timeline.as_ref().map_or_else(Vec::new, |t| warning_lines(t, raster));
        let warnings = lines.len();
        if let Some(i) = scene_for_volume(raster.metadata.volume_scan_epoch, &volumes) {
            let px_per_km = view.geometry(width, height, raster.max_range_km).px_per_km;
            lines.extend(storm_lines(&scenes[i].1, px_per_km, StormLayers::default()));
        }
        (lines, warnings)
    };
    let mut drawn_warnings = 0;
    let renderer = Renderer::new().map_err(|e| e.to_string())?;
    let options = FrameOptions::new(args.width, args.height).with_view(args.view).with_smooth(args.smooth);

    let count = frames.len();
    // A loop can label its SAILS repeats; a single PNG has nothing to compare.
    let cuts: Vec<Option<CutKind>> = if animate { frame_cuts(frames) } else { vec![None; count] };
    let mut site_icao = String::new();
    let mut decorate = |i: usize, raster: &RadarRaster, rgba: &mut [u8]| {
        let mut metadata = raster.metadata.clone();
        if let Some(source) = &resolved.live {
            // The AWIPS-derived id is wrong outside CONUS; the source knows.
            metadata.site_icao = source.site().to_uppercase();
        }
        site_icao.clone_from(&metadata.site_icao);
        if let Some(config) = &args.annotations {
            let label = (count > 1).then(|| format!("{}/{count}", i + 1));
            annotate(
                rgba,
                args.width,
                args.height,
                &metadata,
                config,
                &raster.palette_rgba,
                label,
                cuts[i],
            );
        }
    };

    let summary = if animate {
        let scan_times: Vec<i64> = frames.iter().map(|f| f.scan_epoch).collect();
        let delays: Vec<Duration> = args
            .timing
            .durations(&scan_times)
            .into_iter()
            .map(|d| d.div_f32(args.speed))
            .collect();
        let report = render_animation(
            &renderer,
            &output,
            count,
            |i| load_raster(&frames[i].path),
            &overlays,
            &options,
            &delays,
            |_, raster| {
                let (lines, warnings) = frame_lines(raster);
                drawn_warnings = drawn_warnings.max(warnings);
                lines
            },
            &mut decorate,
        )
        .map_err(|e| e.to_string())?;
        format!(
            "{count} frames, {} colours",
            report
                .palette_len
                .map_or_else(|| "?".to_owned(), |n| n.to_string())
        )
    } else {
        let raster = load_raster(&frames[0].path).map_err(|e| e.to_string())?;
        let sweep = renderer.prepare_sweep(&raster);
        let site = match overlays.is_empty() {
            true => None,
            false => {
                let detail = MapDetail::for_view(&options.view, args.width, args.height, raster.max_range_km);
                Some(renderer.prepare_site(raster.site_lat, raster.site_lon, detail, &overlays).map_err(|e| e.to_string())?)
            }
        };
        let (lines, warnings) = frame_lines(&raster);
        drawn_warnings = warnings;
        let mut rgba = renderer
            .render_prepared_with_lines_rgba(&sweep, site.as_ref(), &lines, &options)
            .map_err(|e| e.to_string())?;
        decorate(0, &raster, &mut rgba);
        let png = encode_png(args.width, args.height, &rgba).map_err(|e| e.to_string())?;
        std::fs::write(&output, png).map_err(|e| format!("writing {}: {e}", output.display()))?;
        "1 frame".to_owned()
    };

    let size = std::fs::metadata(&output).map(|m| m.len()).unwrap_or(0);
    let summary = match timeline {
        Some(_) => format!("{summary}, up to {drawn_warnings} warning polygons"),
        None => summary,
    };
    eprintln!(
        "{} → {} ({summary}, {:.0} KiB, {}×{}, {} map layers, {} on {}) in {:.1?}",
        site_icao,
        output.display(),
        size as f64 / 1024.0,
        args.width,
        args.height,
        overlays.len(),
        renderer.adapter_info().backend,
        renderer.adapter_info().name,
        started.elapsed()
    );
    Ok(())
}

/// How long before the first scan `--live-warnings` looks: a warning issued
/// earlier can still be in effect.
const WARNING_LEAD_SECS: i64 = 2 * 3600;

/// How often `--live-warnings` samples IEM across an archived loop.
const IEM_SAMPLE_SECS: i64 = 600;

/// The warning messages for a loop from `first` to `last` (scan times):
/// from the NWS API, or for an archived event from IEM (the API keeps only
/// about a week).
fn load_warnings(input: &WarningInput, first: i64, last: i64, archived: bool) -> Result<WarningTimeline, String> {
    let messages = match input {
        WarningInput::File(path) => {
            let json = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
            // IEM's features carry `phenomena`; the NWS API's a `parameters` table.
            let parsed = if json.contains("\"phenomena\"") {
                warnings::parse_iem_sbw(&json)
            } else {
                warnings::parse_nws_alerts(&json).map(|(w, _)| w)
            };
            parsed.map_err(|e| format!("{}: {e}", path.display()))?
        }
        WarningInput::Live if archived => {
            // Warnings in effect at each sample, the last scan included.
            let times: Vec<DateTime<Utc>> = (first..last)
                .step_by(IEM_SAMPLE_SECS as usize)
                .chain([last])
                .filter_map(|t| DateTime::from_timestamp(t, 0))
                .collect();
            darxen_fetch::warnings::fetch_iem_warnings(&times).map_err(|e| format!("--live-warnings (IEM): {e}"))?
        }
        WarningInput::Live => {
            let at = |t: i64| DateTime::from_timestamp(t, 0).ok_or(format!("scan time out of range: {t}"));
            let end = at(last + 60)?.max(Utc::now()).min(at(last + 3600)?);
            darxen_fetch::warnings::fetch_warning_history(at(first - WARNING_LEAD_SECS)?, end)
                .map_err(|e| format!("--live-warnings: {e}"))?
        }
    };
    Ok(WarningTimeline::from_messages(messages))
}

/// The warning outlines in effect at `raster`'s scan time, around its radar.
fn warning_lines(timeline: &WarningTimeline, raster: &RadarRaster) -> Vec<FrameLines> {
    let Some(at) = DateTime::from_timestamp(raster.metadata.volume_scan_epoch, 0) else { return Vec::new() };
    let Ok(projection) = RadarProjection::new(raster.site_lat, raster.site_lon, MapExtent::Hemisphere) else {
        return Vec::new();
    };
    timeline
        .active_at(at)
        .into_iter()
        .map(|w| {
            let style = w.style();
            let line =
                LineStyle { color: style.color, width_px: style.width_px, dash: None, casing: Some(WARNING_CASING) };
            FrameLines::ring(&w.project(&projection), line)
        })
        .collect()
}

/// Each frame's cut within the loop ([`classify_cuts`]), from its header;
/// `Unknown` where a header can't be read.
fn frame_cuts(frames: &[InputFrame]) -> Vec<Option<CutKind>> {
    let keys: Vec<Option<CutKey>> =
        frames.iter().map(|f| read_summary(&f.path).ok().flatten().as_ref().map(CutKey::from)).collect();
    let known: Vec<CutKey> = keys.iter().flatten().copied().collect();
    let mut kinds = classify_cuts(&known).into_iter();
    keys.iter().map(|k| Some(k.and_then(|_| kinds.next()).unwrap_or(CutKind::Unknown))).collect()
}

/// Draws the corner text, legend and (in loops) the frame label over a frame.
#[allow(clippy::too_many_arguments)]
fn annotate(
    rgba: &mut [u8],
    width: u32,
    height: u32,
    metadata: &RadarMetadata,
    config: &AnnotationConfig,
    palette: &[u8],
    frame_label: Option<String>,
    cut: Option<CutKind>,
) {
    let local = (config.time != TimeDisplay::Utc)
        .then(|| Local.timestamp_opt(metadata.volume_scan_epoch, 0).single())
        .flatten()
        // chrono has no zone abbreviation; the zone shows as `UTC−5`.
        .map(|t| LocalZone {
            offset_seconds: t.offset().local_minus_utc(),
            abbrev: None,
        });
    let mut blocks = annotation::annotate(metadata, config, local.as_ref(), cut);
    if let Some(label) = frame_label {
        blocks.push(AnnotationBlock {
            corner: Corner::BottomRight,
            lines: vec![label],
        });
    }
    let legend = annotation::legend(metadata, config, palette);
    draw_annotations(
        rgba,
        width,
        height,
        &blocks,
        legend.as_ref().map(|l| (l, palette)),
        1.0,
    );
}

/// Darxen's licenses, then the font's and the crates' (`tools/update-licenses.sh`
/// writes `licenses/rust.txt`), separated by rules.
fn licenses() -> String {
    let rule = "\n".to_owned() + &"-".repeat(78) + "\n\n";
    [
        concat!("Darxen\n\n", include_str!("../../../../LICENSE-MIT")),
        include_str!("../../../../LICENSE-APACHE"),
        concat!(
            "Noto Sans Mono (the overlay text font)\n\n",
            include_str!("../../../../app/assets/fonts/OFL.txt")
        ),
        include_str!("../../licenses/rust.txt"),
    ]
    .join(&rule)
}

fn main() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        // --help and --version.
        Err(e) if !e.use_stderr() => e.exit(),
        Err(e) => {
            let _ = e.print();
            return ExitCode::FAILURE;
        }
    };
    if cli.licenses {
        print!("{}", licenses());
        return ExitCode::SUCCESS;
    }
    let result = {
        let _span = darxen_perf::span("render", "run");
        Args::from_cli(cli).and_then(run)
    };
    write_profile();
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

/// With `DARXEN_PROFILE` set, writes the spans recorded (a Chrome trace for
/// ui.perfetto.dev) to `DARXEN_PROFILE_OUT`, default
/// `darxen-render-trace.json`, and a per-span summary to stderr.
fn write_profile() {
    if !darxen_perf::enabled() {
        return;
    }
    let events = darxen_perf::take_events();
    let mut by_name: std::collections::BTreeMap<String, Vec<i64>> = Default::default();
    for e in &events {
        if e.kind == darxen_perf::EventKind::Span {
            by_name.entry(format!("{}/{}", e.cat, e.name)).or_default().push(e.dur_us);
        }
    }
    eprintln!("{:<32}{:>7}{:>11}{:>11}{:>11}", "span", "count", "total ms", "p50 ms", "max ms");
    for (name, mut durs) in by_name {
        durs.sort_unstable();
        let ms = |us: i64| us as f64 / 1000.0;
        let total: i64 = durs.iter().sum();
        eprintln!("{name:<32}{:>7}{:>11.1}{:>11.2}{:>11.2}", durs.len(), ms(total), ms(durs[durs.len() / 2]), ms(*durs.last().unwrap_or(&0)));
    }
    let path = std::env::var("DARXEN_PROFILE_OUT").unwrap_or_else(|_| "darxen-render-trace.json".to_owned());
    match std::fs::write(&path, darxen_perf::chrome_trace_json(&events, std::process::id())) {
        Ok(()) => eprintln!("profile written to {path}"),
        Err(e) => eprintln!("writing {path}: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn licenses_include_the_font_and_crates() {
        let text = licenses();
        assert!(text.contains("SIL Open Font License"));
        assert!(text.contains("Apache License"));
        assert!(text.contains("wgpu"));
        let cli = Cli::try_parse_from(["darxen-render", "--licenses"]).unwrap();
        assert!(cli.licenses, "--licenses needs no input");
    }

    fn args(list: &[&str]) -> Result<Args, String> {
        let cli = Cli::try_parse_from(std::iter::once(&"darxen-render").chain(list)).map_err(|e| e.to_string())?;
        Args::from_cli(cli)
    }

    #[test]
    fn the_command_line_is_consistent() {
        Cli::command().debug_assert();
    }

    #[test]
    fn archive_sources_and_shots() {
        let dir = std::env::temp_dir().join(format!("darxen-render-archive-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("event.json"),
            r#"{"slug":"ian-2022","title":"Hurricane Ian landfall","sites":["KTBW"],
               "start":"2022-09-28T15:00:00Z","end":"2022-09-28T21:00:00Z","focus":"2022-09-28T19:05:00Z"}"#,
        )
        .unwrap();
        std::fs::write(
            dir.join("shots.toml"),
            "[[shot]]\nname = 'eye'\nproduct = 'N0B'\nat = '2022-09-28T19:20Z'\nsize = '1920x1080'\nzoom = 2\n\
             center-km = [-60, -110]\nannotations = false\noutput = 'eye.png'\n",
        )
        .unwrap();
        let d = dir.to_str().unwrap();
        let at = |s: &str| archive::parse_time(s).unwrap();

        let a = args(&["--archive", d, "--product", "N0Q"]).unwrap();
        let Input::Archive { source, at: when, frames, .. } = &a.input else { panic!("not archive") };
        assert_eq!((source.to_string(), *when, *frames), ("KTBW/DS.p94r0".to_owned(), at("2022-09-28T19:05Z"), 1), "the focus");

        // The shot fills in; the command line wins.
        let a = args(&["--archive", d, "--shot", "eye", "--zoom", "3"]).unwrap();
        let Input::Archive { source, at: when, .. } = &a.input else { panic!("not archive") };
        assert_eq!((source.product().name(), *when), ("00n0b", at("2022-09-28T19:20Z")));
        assert_eq!(
            (a.width, a.height, a.view.zoom, a.view.center),
            (1920, 1080, 3.0, Point { x_km: -60.0, y_km: -110.0 })
        );
        assert!(a.annotations.is_none());
        assert_eq!(a.output, Some(PathBuf::from("eye.png")));

        assert!(args(&["--archive", d, "--site", "KTLX"]).unwrap_err().contains("not in archive event ian-2022"));
        assert!(args(&["--archive", d, "--shot", "nope"]).unwrap_err().contains("no shot"));
        assert!(args(&["--archive", d, "--live", "KTBW"]).is_err());
        assert!(args(&["--live", "KTBW", "--at", "2022-09-28T19:05Z"]).is_err(), "--at is for --archive");
        assert!(args(&["--live", "KTBW", "--shot", "eye"]).is_err());
        assert!(args(&["--archive", d, "--at", "noon"]).is_err());
        assert!(args(&["--archive", "/nonexistent/event"]).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn defaults_and_options() {
        let a = args(&["scan.sn"]).unwrap();
        assert_eq!((a.width, a.height, a.view), (1024, 1024, View::default()));
        assert_eq!(a.input, Input::Paths(vec![PathBuf::from("scan.sn")]));
        assert_eq!(a.output, None, "named after the input");
        assert_eq!(a.annotations, Some(AnnotationConfig::default()));
        assert_eq!(
            (a.timing, a.speed, a.frame_index),
            (UniformTiming::default(), 1.0, None)
        );

        let a = args(&[
            "scan.sn",
            "--zoom",
            "6",
            "--center-km",
            "-10, 20",
            "--size",
            "800x600",
            "-o",
            "x.png",
        ])
        .unwrap();
        assert_eq!(
            a.view,
            View {
                zoom: 6.0,
                center: Point { x_km: -10.0, y_km: 20.0 }
            }
        );
        assert_eq!(
            (a.width, a.height, a.output),
            (800, 600, Some(PathBuf::from("x.png")))
        );
    }

    #[test]
    fn several_files_and_loop_options() {
        let a = args(&[
            "a.sn",
            "b.sn",
            "c.sn",
            "--delay",
            "100",
            "--last-delay",
            "2000",
            "--speed",
            "2",
        ])
        .unwrap();
        assert_eq!(
            a.input,
            Input::Paths(["a.sn", "b.sn", "c.sn"].map(PathBuf::from).to_vec())
        );
        let ms = Duration::from_millis;
        assert_eq!(
            a.timing,
            UniformTiming {
                frame: ms(100),
                last_dwell: ms(2000)
            }
        );
        assert_eq!(a.speed, 2.0);
        assert_eq!(
            args(&["dir", "--frame-index", "3"]).unwrap().frame_index,
            Some(3)
        );
        assert!(args(&["a.sn", "--speed", "0"]).is_err());
        assert!(args(&["a.sn", "--delay", "-5"]).is_err());
        assert!(
            args(&["a.sn", "--frames", "4"]).is_err(),
            "--frames is for --live"
        );
    }

    #[test]
    fn warning_sources() {
        assert_eq!(args(&["a.sn"]).unwrap().warnings, None);
        assert_eq!(
            args(&["a.sn", "--warnings", "w.json"]).unwrap().warnings,
            Some(WarningInput::File("w.json".into()))
        );
        assert_eq!(args(&["--live", "KTBW", "--live-warnings"]).unwrap().warnings, Some(WarningInput::Live));
        assert!(args(&["a.sn", "--warnings", "w.json", "--live-warnings"]).is_err(), "one source");
        assert!(args(&["a.sn", "--warnings"]).is_err(), "needs a file");
    }

    #[test]
    fn live_sources() {
        let a = args(&["--live", "tbw", "--cache-dir", "/tmp/c", "--zoom", "2"]).unwrap();
        let expected = SourceId::new("KTBW", "DS.p94r0").unwrap();
        assert_eq!(
            a.input,
            Input::Live {
                source: expected,
                cache_dir: PathBuf::from("/tmp/c"),
                frames: 1
            }
        );

        let a = args(&["--live", "KTLX", "--product", "N0U", "--frames", "12"]).unwrap();
        let Input::Live {
            source,
            cache_dir,
            frames,
        } = a.input
        else {
            panic!("not live")
        };
        assert_eq!(
            (source.site(), source.product().dir().as_str()),
            ("ktlx", "DS.p99v0")
        );
        assert_eq!((cache_dir, frames), (default_cache_dir(), 12));

        assert!(
            args(&["scan.sn", "--live", "KTBW"]).is_err(),
            "file and live"
        );
        assert!(
            args(&["scan.sn", "--product", "N0U"]).is_err(),
            "product without live"
        );
        assert!(args(&["--live", "K/TBW"]).is_err());
        assert!(args(&["--live", "KTBW", "--product", "bogus!"]).is_err());
        assert!(args(&["--live", "KTBW", "--frames", "0"]).is_err());
    }

    #[test]
    fn annotation_flags() {
        assert_eq!(
            args(&["scan.sn", "--no-annotations", "--time", "utc"])
                .unwrap()
                .annotations,
            None
        );
        let a = args(&[
            "scan.sn",
            "--no-legend",
            "--time",
            "local",
            "--velocity-units",
            "mph",
            "--sails",
        ])
        .unwrap();
        let expected = AnnotationConfig {
            time: TimeDisplay::Local,
            velocity_units: VelocityUnits::Mph,
            show_legend: false,
            show_sails: true,
            ..Default::default()
        };
        assert_eq!(a.annotations, Some(expected));
        assert!(args(&["scan.sn", "--time", "est"]).is_err());
        assert!(args(&["scan.sn", "--velocity-units", "furlongs"]).is_err());
    }

    #[test]
    fn bad_arguments_are_reported() {
        assert!(args(&[]).is_err());
        assert!(args(&["a", "--zoom", "0"]).is_err());
        assert!(args(&["a", "--size", "800"]).is_err());
        assert!(args(&["a", "--frobnicate"]).is_err());
    }

    #[test]
    fn several_frames_need_an_animation_format() {
        let fixture = format!(
            "{}/../darxen_core/tests/fixtures/p94r0-sample.sn",
            env!("CARGO_MANIFEST_DIR")
        );
        let mut a = args(&[&fixture, &fixture, "-o", "loop.png"]).unwrap();
        let err = run(a).err().unwrap();
        assert!(
            err.contains(".gif") && err.contains("--frame-index"),
            "{err}"
        );
        a = args(&[&fixture, "--frame-index", "5"]).unwrap();
        assert!(run(a).err().unwrap().contains("only 1 frames"));
    }
}
