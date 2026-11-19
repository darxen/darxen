//! `darxen-render`: render a NEXRAD Level III file to PNG without a display.
//!
//! ```text
//! darxen-render <level3-file> [-o out.png] [--size WxH] [--zoom Z]
//!               [--center-km EAST,NORTH] [--overlays-dir DIR]
//!               [--no-annotations] [--no-legend] [--time utc|local|both]
//!               [--velocity-units kt|mps|mph]
//! darxen-render --live SITE [--product PRODUCT] [--cache-dir DIR] [options]
//! ```
//!
//! The site, times, product and a colour legend are drawn over the frame as
//! in the app; `--no-annotations` leaves the bare render. `--time local`
//! (and the default `both`) uses this machine's UTC offset at the scan time.
//!
//! `--live KTBW` renders the newest scan from the NWS server
//! (`tgftp.nws.noaa.gov`), through the same on-disk cache the app uses: a
//! scan already cached is not downloaded again, and the server is listed at
//! most once a minute per product. `--product` takes an RPG directory
//! (`DS.p94r0`) or an alias (`N0Q`, `N0U`, `TR0`, …; default `P94R0`).
//!
//! `--overlays-dir` takes a directory laid out like `app/assets/shapefiles`
//! (rivers, highways, counties, states); whichever layers exist are drawn in
//! the app's styles.

use std::{path::PathBuf, process::ExitCode, time::Instant};

use darxen_core::{
    annotation::{self, AnnotationConfig, LocalZone, TimeDisplay, VelocityUnits},
    radar::{self, RadarMetadata, RadarRaster},
};
use darxen_fetch::{
    chrono::{Local, TimeZone},
    default_cache_dir, CacheConfig, ProductSpec, RadarCache, SourceId,
};
use darxen_render::{annotate::draw_annotations, encode_png, standard_layers, FrameOptions, Overlay, Renderer, View};

const USAGE: &str = "usage: darxen-render (<level3-file> | --live SITE [--product PRODUCT] [--cache-dir DIR]) \
[-o out.png] [--size WxH] [--zoom Z] [--center-km EAST,NORTH] [--overlays-dir DIR] \
[--no-annotations] [--no-legend] [--time utc|local|both] [--velocity-units kt|mps|mph]";

#[derive(Debug, PartialEq)]
enum Input {
    File(PathBuf),
    Live { source: SourceId, cache_dir: PathBuf },
}

struct Args {
    input: Input,
    /// `None`: next to the input file, or named after the live scan.
    output: Option<PathBuf>,
    width: u32,
    height: u32,
    view: View,
    overlays_dir: Option<PathBuf>,
    /// `None` with `--no-annotations`.
    annotations: Option<AnnotationConfig>,
}

fn parse_args(mut args: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut input = None;
    let mut output = None;
    let (mut width, mut height) = (1024, 1024);
    let mut view = View::default();
    let mut overlays_dir = None;
    let mut annotations = Some(AnnotationConfig::default());
    let mut config = AnnotationConfig::default();
    let (mut live, mut product, mut cache_dir) = (None, None, None);

    while let Some(arg) = args.next() {
        let mut value = |name: &str| args.next().ok_or_else(|| format!("{name} needs a value"));
        match arg.as_str() {
            "-h" | "--help" => return Err(USAGE.into()),
            "-o" | "--output" => output = Some(PathBuf::from(value(&arg)?)),
            "--size" => {
                let v = value(&arg)?;
                let (w, h) = v.split_once(['x', 'X']).ok_or(format!("--size: expected WxH, got {v}"))?;
                width = w.parse().map_err(|_| format!("--size: bad width {w}"))?;
                height = h.parse().map_err(|_| format!("--size: bad height {h}"))?;
            }
            "--zoom" => {
                let v = value(&arg)?;
                view.zoom = v.parse().map_err(|_| format!("--zoom: bad number {v}"))?;
                if !(view.zoom.is_finite() && view.zoom > 0.0) {
                    return Err("--zoom must be positive".into());
                }
            }
            "--center-km" => {
                let v = value(&arg)?;
                let (x, y) = v.split_once(',').ok_or(format!("--center-km: expected EAST,NORTH, got {v}"))?;
                view.center_km = [
                    x.trim().parse().map_err(|_| format!("--center-km: bad number {x}"))?,
                    y.trim().parse().map_err(|_| format!("--center-km: bad number {y}"))?,
                ];
            }
            "--overlays-dir" => overlays_dir = Some(PathBuf::from(value(&arg)?)),
            "--live" => live = Some(value(&arg)?),
            "--product" => product = Some(ProductSpec::parse(&value(&arg)?).map_err(|e| e.to_string())?),
            "--cache-dir" => cache_dir = Some(PathBuf::from(value(&arg)?)),
            "--no-annotations" => annotations = None,
            "--no-legend" => config.show_legend = false,
            "--time" => {
                config.time = match value(&arg)?.as_str() {
                    "utc" => TimeDisplay::Utc,
                    "local" => TimeDisplay::Local,
                    "both" => TimeDisplay::Both,
                    other => return Err(format!("--time: expected utc, local or both, got {other}")),
                }
            }
            "--velocity-units" => {
                config.velocity_units = match value(&arg)?.as_str() {
                    "kt" => VelocityUnits::Knots,
                    "mps" => VelocityUnits::MetersPerSecond,
                    "mph" => VelocityUnits::Mph,
                    other => return Err(format!("--velocity-units: expected kt, mps or mph, got {other}")),
                }
            }
            flag if flag.starts_with('-') => return Err(format!("unknown option {flag}\n{USAGE}")),
            path if input.is_none() => input = Some(PathBuf::from(path)),
            extra => return Err(format!("unexpected argument {extra}\n{USAGE}")),
        }
    }
    let input = match (input, live) {
        (Some(_), Some(_)) => return Err(format!("give a file or --live, not both\n{USAGE}")),
        (None, None) => return Err(USAGE.into()),
        (Some(path), None) => {
            if product.is_some() || cache_dir.is_some() {
                return Err("--product and --cache-dir only apply to --live".into());
            }
            Input::File(path)
        }
        (None, Some(site)) => Input::Live {
            source: SourceId::with_product(&site, product.unwrap_or_default()).map_err(|e| e.to_string())?,
            cache_dir: cache_dir.unwrap_or_else(default_cache_dir),
        },
    };
    let annotations = annotations.map(|_| config);
    Ok(Args { input, output, width, height, view, overlays_dir, annotations })
}

fn run(args: Args) -> Result<(), String> {
    let started = Instant::now();
    let (input, bytes, default_output) = match &args.input {
        Input::File(path) => {
            let bytes = std::fs::read(path).map_err(|e| format!("reading {}: {e}", path.display()))?;
            (path.clone(), bytes, path.with_extension("png"))
        }
        Input::Live { source, cache_dir } => {
            let cache = RadarCache::nws(CacheConfig::new(cache_dir));
            let report = cache.sync(source, 1).map_err(|e| format!("{source}: {e}"))?;
            for e in &report.errors {
                eprintln!("warning: {source}: {e}");
            }
            let frame = report.frames.last().ok_or(format!("{source}: no frames"))?;
            eprintln!(
                "{source}: scan {} {}",
                frame.scan_time.format("%Y-%m-%d %H:%M:%SZ"),
                match (report.listed, report.downloaded) {
                    (_, 0) if !report.errors.is_empty() => "from the cache (server unreachable)",
                    (false, _) => "from the cache (checked under a minute ago)",
                    (true, 0) => "from the cache (still the newest)",
                    (true, _) => "downloaded",
                }
            );
            let name = format!(
                "{}_{}_{}.png",
                source.site(),
                source.product().name(),
                frame.scan_time.format("%Y%m%dT%H%M%SZ")
            );
            (frame.path.clone(), frame.read().map_err(|e| e.to_string())?, PathBuf::from(name))
        }
    };
    let output = args.output.clone().unwrap_or(default_output);
    let product = radar::parse(&bytes).map_err(|e| format!("decoding {}: {e}", input.display()))?;
    let raster = RadarRaster::from_product(&product).map_err(|e| e.to_string())?;

    let layers = match &args.overlays_dir {
        Some(dir) => standard_layers(dir).map_err(|e| format!("{}: {e}", dir.display()))?,
        None => Vec::new(),
    };
    if let Some(dir) = &args.overlays_dir
        && layers.is_empty()
    {
        eprintln!("warning: no map layers found in {}", dir.display());
    }
    let overlays: Vec<_> = layers.iter().map(|(_, layer, style)| Overlay { layer, style: *style }).collect();

    let renderer = Renderer::new().map_err(|e| e.to_string())?;
    let options = FrameOptions::new(args.width, args.height).with_view(args.view);
    let mut rgba = renderer.render_rgba(&raster, &overlays, &options).map_err(|e| e.to_string())?;
    let mut metadata = raster.metadata.clone();
    if let Input::Live { source, .. } = &args.input {
        // The AWIPS-derived id is wrong outside CONUS; the source knows.
        metadata.site_icao = source.site().to_uppercase();
    }
    if let Some(config) = &args.annotations {
        annotate(&mut rgba, args.width, args.height, &metadata, config, &raster.palette_rgba);
    }
    let png = encode_png(args.width, args.height, &rgba).map_err(|e| e.to_string())?;
    std::fs::write(&output, png).map_err(|e| format!("writing {}: {e}", output.display()))?;

    eprintln!(
        "{} product {} from {} → {} ({}×{}, {} map layers, {} on {}) in {:.0?}",
        input.display(),
        metadata.product_code,
        metadata.site_icao,
        output.display(),
        args.width,
        args.height,
        overlays.len(),
        renderer.adapter_info().backend,
        renderer.adapter_info().name,
        started.elapsed()
    );
    Ok(())
}

/// Draws the corner text and legend for `metadata` over the frame.
fn annotate(rgba: &mut [u8], width: u32, height: u32, metadata: &RadarMetadata, config: &AnnotationConfig, palette: &[u8]) {
    let local = (config.time != TimeDisplay::Utc)
        .then(|| Local.timestamp_opt(metadata.volume_scan_epoch, 0).single())
        .flatten()
        // chrono has no zone abbreviation; the zone shows as `UTC−5`.
        .map(|t| LocalZone { offset_seconds: t.offset().local_minus_utc(), abbrev: None });
    let blocks = annotation::annotate(metadata, config, local.as_ref());
    let legend = annotation::legend(metadata, config, palette);
    draw_annotations(rgba, width, height, &blocks, legend.as_ref().map(|l| (l, palette)), 1.0);
}

fn main() -> ExitCode {
    match parse_args(std::env::args().skip(1)).and_then(run) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Result<Args, String> {
        parse_args(list.iter().map(|s| s.to_string()))
    }

    #[test]
    fn defaults_and_options() {
        let a = args(&["scan.sn"]).unwrap();
        assert_eq!((a.width, a.height, a.view), (1024, 1024, View::default()));
        assert_eq!(a.input, Input::File(PathBuf::from("scan.sn")));
        assert_eq!(a.output, None, "next to the input");
        assert_eq!(a.annotations, Some(AnnotationConfig::default()));

        let a = args(&["scan.sn", "--zoom", "6", "--center-km", "-10, 20", "--size", "800x600", "-o", "x.png"])
            .unwrap();
        assert_eq!(a.view, View { zoom: 6.0, center_km: [-10.0, 20.0] });
        assert_eq!((a.width, a.height, a.output), (800, 600, Some(PathBuf::from("x.png"))));
    }

    #[test]
    fn live_sources() {
        let a = args(&["--live", "tbw", "--cache-dir", "/tmp/c", "--zoom", "2"]).unwrap();
        let expected = SourceId::new("KTBW", "DS.p94r0").unwrap();
        assert_eq!(a.input, Input::Live { source: expected, cache_dir: PathBuf::from("/tmp/c") });

        let a = args(&["--live", "KTLX", "--product", "N0U"]).unwrap();
        let Input::Live { source, cache_dir } = a.input else { panic!("not live") };
        assert_eq!((source.site(), source.product().dir().as_str()), ("ktlx", "DS.p99v0"));
        assert_eq!(cache_dir, default_cache_dir());

        assert!(args(&["scan.sn", "--live", "KTBW"]).is_err(), "file and live");
        assert!(args(&["scan.sn", "--product", "N0U"]).is_err(), "product without live");
        assert!(args(&["--live", "K/TBW"]).is_err());
        assert!(args(&["--live", "KTBW", "--product", "bogus!"]).is_err());
    }

    #[test]
    fn annotation_flags() {
        assert_eq!(args(&["scan.sn", "--no-annotations", "--time", "utc"]).unwrap().annotations, None);
        let a = args(&["scan.sn", "--no-legend", "--time", "local", "--velocity-units", "mph"]).unwrap();
        let expected = AnnotationConfig {
            time: TimeDisplay::Local,
            velocity_units: VelocityUnits::Mph,
            show_legend: false,
            ..Default::default()
        };
        assert_eq!(a.annotations, Some(expected));
        assert!(args(&["scan.sn", "--time", "est"]).is_err());
        assert!(args(&["scan.sn", "--velocity-units", "furlongs"]).is_err());
    }

    #[test]
    fn bad_arguments_are_reported() {
        assert!(args(&[]).is_err());
        assert!(args(&["a", "b"]).is_err());
        assert!(args(&["a", "--zoom", "0"]).is_err());
        assert!(args(&["a", "--size", "800"]).is_err());
        assert!(args(&["a", "--frobnicate"]).is_err());
    }
}
