//! `darxen-render`: render a NEXRAD Level III file to PNG without a display.
//!
//! ```text
//! darxen-render <level3-file> [-o out.png] [--size WxH] [--zoom Z]
//!               [--center-km EAST,NORTH] [--overlays-dir DIR]
//! ```
//!
//! `--overlays-dir` takes a directory laid out like `app/assets/shapefiles`
//! (rivers, highways, counties, states); whichever layers exist are drawn in
//! the app's styles.

use std::{path::PathBuf, process::ExitCode, time::Instant};

use darxen_core::{parse, RadarRaster};
use darxen_render::{encode_png, standard_layers, FrameOptions, Overlay, Renderer, View};

const USAGE: &str = "usage: darxen-render <level3-file> [-o out.png] [--size WxH] [--zoom Z] \
[--center-km EAST,NORTH] [--overlays-dir DIR]";

struct Args {
    input: PathBuf,
    output: PathBuf,
    width: u32,
    height: u32,
    view: View,
    overlays_dir: Option<PathBuf>,
}

fn parse_args(mut args: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut input = None;
    let mut output = None;
    let (mut width, mut height) = (1024, 1024);
    let mut view = View::default();
    let mut overlays_dir = None;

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
            flag if flag.starts_with('-') => return Err(format!("unknown option {flag}\n{USAGE}")),
            path if input.is_none() => input = Some(PathBuf::from(path)),
            extra => return Err(format!("unexpected argument {extra}\n{USAGE}")),
        }
    }
    let input = input.ok_or(USAGE)?;
    let output = output.unwrap_or_else(|| input.with_extension("png"));
    Ok(Args { input, output, width, height, view, overlays_dir })
}

fn run(args: Args) -> Result<(), String> {
    let started = Instant::now();
    let bytes = std::fs::read(&args.input).map_err(|e| format!("reading {}: {e}", args.input.display()))?;
    let product = parse(&bytes).map_err(|e| format!("decoding {}: {e}", args.input.display()))?;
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
    let rgba = renderer.render_rgba(&raster, &overlays, &options).map_err(|e| e.to_string())?;
    let png = encode_png(args.width, args.height, &rgba).map_err(|e| e.to_string())?;
    std::fs::write(&args.output, png).map_err(|e| format!("writing {}: {e}", args.output.display()))?;

    eprintln!(
        "{} product {} from K{} → {} ({}×{}, {} map layers, {} on {}) in {:.0?}",
        args.input.display(),
        raster.product_code,
        raster.site_id,
        args.output.display(),
        args.width,
        args.height,
        overlays.len(),
        renderer.adapter_info().backend,
        renderer.adapter_info().name,
        started.elapsed()
    );
    Ok(())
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
        assert_eq!(a.output, PathBuf::from("scan.png"));

        let a = args(&["scan.sn", "--zoom", "6", "--center-km", "-10, 20", "--size", "800x600", "-o", "x.png"])
            .unwrap();
        assert_eq!(a.view, View { zoom: 6.0, center_km: [-10.0, 20.0] });
        assert_eq!((a.width, a.height, a.output), (800, 600, PathBuf::from("x.png")));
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
