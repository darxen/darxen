//! `darxen-archive`: downloads notable weather events' Level III products
//! from the public archives, for replay in the app and `darxen-render`.
//!
//! ```text
//! darxen-archive list [--root DIR]
//! darxen-archive fetch [<slug>…] [--root DIR] [--products showcase|all|N0B,N0G,…] [--dry-run]
//! darxen-archive probe <SITE> <start> <end> [--source aws|gcp] [--root DIR]
//! ```
//!
//! Events are listed in `<root>/events.toml` (see `darxen_fetch::archive`).
//! The root is `--root`, else `$DARXEN_ARCHIVE` (its parent when that names
//! an event directory), else the `archive` directory next to this
//! workspace. Files already present are not downloaded again.

use std::{
    path::{Path, PathBuf},
    process::ExitCode,
};

use darxen_fetch::archive::{
    self, event_status, fetch_event, parse_events, parse_time, ArchiveSource, AwsLevel3, Event, FetchOptions,
    GcpDailyTar, Products, SourceKind, DOWNLOADS_DIR, EVENTS_FILE, EVENT_JSON,
};

const USAGE: &str = "usage:
  darxen-archive list [--root DIR]
  darxen-archive fetch [<slug>…] [--root DIR] [--products showcase|all|N0B,N0G,…] [--dry-run]
  darxen-archive probe <SITE> <start> <end> [--source aws|gcp] [--root DIR]";

/// The archive root: `--root`, `$DARXEN_ARCHIVE`, or `../archive` beside the
/// workspace.
fn default_root() -> PathBuf {
    if let Ok(dir) = std::env::var("DARXEN_ARCHIVE")
        && !dir.trim().is_empty()
    {
        let dir = PathBuf::from(dir);
        // An event directory (as the replay takes it): its root.
        if dir.join(EVENT_JSON).exists()
            && let Some(parent) = dir.parent()
        {
            return parent.to_owned();
        }
        return dir;
    }
    let beside = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../archive");
    std::fs::canonicalize(&beside).unwrap_or(beside)
}

fn load_events(root: &Path) -> Result<Vec<Event>, String> {
    let path = root.join(EVENTS_FILE);
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    parse_events(&text).map_err(|e| e.to_string())
}

fn megabytes(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1e6)
}

struct Args {
    command: String,
    positional: Vec<String>,
    root: Option<PathBuf>,
    products: Option<Products>,
    source: Option<SourceKind>,
    dry_run: bool,
}

fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Args, String> {
    let mut args = args.into_iter();
    let command = args.next().ok_or(USAGE)?;
    let mut out = Args { command, positional: Vec::new(), root: None, products: None, source: None, dry_run: false };
    while let Some(arg) = args.next() {
        let mut value = |name: &str| args.next().ok_or_else(|| format!("{name} needs a value"));
        match arg.as_str() {
            "--root" => out.root = Some(PathBuf::from(value("--root")?)),
            "--products" => out.products = Some(Products::parse(&value("--products")?).map_err(|e| e.to_string())?),
            "--source" => {
                out.source = Some(match value("--source")?.as_str() {
                    "aws" => SourceKind::Aws,
                    "gcp" => SourceKind::Gcp,
                    other => return Err(format!("--source {other}: expected aws or gcp")),
                })
            }
            "--dry-run" => out.dry_run = true,
            "-h" | "--help" => return Err(USAGE.into()),
            flag if flag.starts_with("--") => return Err(format!("unknown option {flag}\n{USAGE}")),
            _ => out.positional.push(arg),
        }
    }
    Ok(out)
}

fn list(root: &Path) -> Result<(), String> {
    let events = load_events(root)?;
    println!("{:<20} {:<18} {:>8} {:>8} {:>10}  title", "slug", "sites", "files", "missing", "size");
    for event in &events {
        let status = event_status(root, event);
        let missing = if status.fetched { status.missing.to_string() } else { "?".to_owned() };
        println!(
            "{:<20} {:<18} {:>8} {:>8} {:>10}  {}",
            event.slug,
            event.sites.join(","),
            status.present,
            missing,
            megabytes(status.bytes),
            event.title
        );
    }
    println!("({} events in {}; missing is `?` until fetched)", events.len(), root.join(EVENTS_FILE).display());
    Ok(())
}

fn fetch(root: &Path, args: &Args) -> Result<(), String> {
    let events = load_events(root)?;
    let chosen: Vec<&Event> = if args.positional.is_empty() {
        events.iter().collect()
    } else {
        args.positional
            .iter()
            .map(|slug| events.iter().find(|e| &e.slug == slug).ok_or_else(|| format!("no event {slug} in {EVENTS_FILE}")))
            .collect::<Result<_, _>>()?
    };
    let options = FetchOptions { dry_run: args.dry_run, products: args.products.clone() };
    let mut failed = false;
    for event in chosen {
        eprintln!("== {} ({}, {} – {}, {})", event.slug, event.sites.join(","), event.start, event.end, event.source().name());
        match fetch_event(event, root, &options, &|line| eprintln!("  {line}")) {
            Ok(report) => {
                for (site, r) in &report.sites {
                    let files: usize = r.found.values().sum();
                    let verb = if args.dry_run { "to download" } else { "downloaded" };
                    println!(
                        "{} {site}: {} products, {files} files; {} {verb} ({}), {} present{}",
                        event.slug,
                        r.found.len(),
                        if args.dry_run { files - r.skipped } else { r.downloaded },
                        megabytes(r.bytes),
                        r.skipped,
                        if r.errors.is_empty() { String::new() } else { format!(", {} errors", r.errors.len()) }
                    );
                    for e in r.errors.iter().take(5) {
                        eprintln!("  error: {e}");
                    }
                    failed |= !r.errors.is_empty();
                }
            }
            Err(e) => {
                eprintln!("{}: {e}", event.slug);
                failed = true;
            }
        }
    }
    if failed { Err("some files could not be fetched".into()) } else { Ok(()) }
}

fn probe(root: &Path, args: &Args) -> Result<(), String> {
    let [site, start, end] = &args.positional[..] else { return Err(USAGE.into()) };
    let site = site.to_ascii_uppercase();
    let start = parse_time(start).ok_or(format!("bad start {start}"))?;
    let end = parse_time(end).ok_or(format!("bad end {end}"))?;
    let source: Box<dyn ArchiveSource> = match args.source.unwrap_or_else(|| SourceKind::for_start(start)) {
        SourceKind::Aws => Box::new(AwsLevel3::default()),
        SourceKind::Gcp => Box::new(GcpDailyTar::new(root.join(DOWNLOADS_DIR))),
    };
    let found = source.probe(&site, start, end).map_err(|e| e.to_string())?;
    let showcase = archive::select_showcase(&found.keys().cloned().collect());
    for (product, n) in &found {
        let mark = if showcase.contains(product) { " *" } else { "" };
        println!("{product} {n:>5}{mark}");
    }
    println!("{site} {start} – {end} ({}): {} products; * = showcase", source.kind().name(), found.len());
    Ok(())
}

fn main() -> ExitCode {
    let args = match parse_args(std::env::args().skip(1)) {
        Ok(args) => args,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    let root = args.root.clone().unwrap_or_else(default_root);
    let result = match args.command.as_str() {
        "list" => list(&root),
        "fetch" => fetch(&root, &args),
        "probe" => probe(&root, &args),
        other => Err(format!("unknown command {other}\n{USAGE}")),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("darxen-archive: {e}");
            ExitCode::FAILURE
        }
    }
}
