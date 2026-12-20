//! `darxen-archive`: downloads notable weather events' Level III products
//! from the public archives, for replay in the app and `darxen-render`.
//!
//! ```text
//! darxen-archive list [--root DIR]
//! darxen-archive fetch [<slug>…] [--root DIR] [--products showcase|all|N0B,N0G,…] [--level2] [--dry-run]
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

use clap::{Parser, Subcommand, ValueEnum};
use darxen_fetch::chrono::{DateTime, Utc};
use darxen_fetch::archive::{
    self, parse_time, ArchiveSource, AwsLevel3, Event, FetchOptions, GcpDailyTar, Products, SourceKind, DOWNLOADS_DIR,
    EVENTS_FILE, EVENT_JSON,
};

/// Downloads notable weather events' Level III products from the public
/// archives, for replay in the app and `darxen-render`.
#[derive(Debug, Parser)]
#[command(name = "darxen-archive", version)]
struct Cli {
    /// The archive root (default: `$DARXEN_ARCHIVE`, else `archive` beside
    /// the workspace).
    #[arg(long, global = true, value_name = "DIR")]
    root: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Lists the events and what is on disk.
    List,
    /// Downloads events (all of them without slugs).
    Fetch {
        slugs: Vec<String>,
        /// `showcase`, `all` or a list like `N0B,N0G` (default: each event's).
        #[arg(long, value_name = "showcase|all|N0B,N0G,…", value_parser = parse_products)]
        products: Option<Products>,
        /// Also the sites' Level II volumes, for the 3D view (6–20 MB each,
        /// one every 4–10 minutes).
        #[arg(long)]
        level2: bool,
        /// Lists what would be downloaded.
        #[arg(long)]
        dry_run: bool,
    },
    /// Counts the files of each product a site has in a window.
    Probe {
        site: String,
        #[arg(value_parser = parse_when)]
        start: DateTime<Utc>,
        #[arg(value_parser = parse_when)]
        end: DateTime<Utc>,
        /// The archive to ask (default: by date).
        #[arg(long)]
        source: Option<Source>,
    },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum Source {
    Aws,
    Gcp,
}

impl From<Source> for SourceKind {
    fn from(s: Source) -> Self {
        match s {
            Source::Aws => SourceKind::Aws,
            Source::Gcp => SourceKind::Gcp,
        }
    }
}

fn parse_products(text: &str) -> Result<Products, String> {
    Products::parse(text).map_err(|e| e.to_string())
}

fn parse_when(text: &str) -> Result<DateTime<Utc>, String> {
    parse_time(text).ok_or(format!("bad time {text}, expected like 2022-09-28T19:05Z"))
}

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
    Event::parse_all(&text).map_err(|e| e.to_string())
}

fn megabytes(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1e6)
}

fn list(root: &Path) -> Result<(), String> {
    let events = load_events(root)?;
    println!("{:<20} {:<18} {:>8} {:>8} {:>10}  title", "slug", "sites", "files", "missing", "size");
    for event in &events {
        let status = event.status(root);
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

fn fetch(root: &Path, slugs: &[String], products: Option<Products>, level2: bool, dry_run: bool) -> Result<(), String> {
    let events = load_events(root)?;
    let chosen: Vec<&Event> = if slugs.is_empty() {
        events.iter().collect()
    } else {
        slugs
            .iter()
            .map(|slug| events.iter().find(|e| &e.slug == slug).ok_or_else(|| format!("no event {slug} in {EVENTS_FILE}")))
            .collect::<Result<_, _>>()?
    };
    let options = FetchOptions { dry_run, products, level2 };
    let mut failed = false;
    for event in chosen {
        eprintln!("== {} ({}, {} – {}, {})", event.slug, event.sites.join(","), event.start, event.end, event.source().name());
        match event.fetch(root, &options, &|line| eprintln!("  {line}")) {
            Ok(report) => {
                for (site, r) in &report.sites {
                    let files: usize = r.found.values().sum();
                    let verb = if dry_run { "to download" } else { "downloaded" };
                    println!(
                        "{} {site}: {} products, {files} files; {} {verb} ({}), {} present{}",
                        event.slug,
                        r.found.len(),
                        if dry_run { files - r.skipped } else { r.downloaded },
                        megabytes(r.bytes),
                        r.skipped,
                        if r.errors.is_empty() { String::new() } else { format!(", {} errors", r.errors.len()) }
                    );
                    for e in r.errors.iter().take(5) {
                        eprintln!("  error: {e}");
                    }
                    failed |= !r.errors.is_empty();
                }
                for (site, r) in &report.level2 {
                    let verb = if dry_run { "to download" } else { "downloaded" };
                    println!(
                        "{} {site}: {} Level II volumes; {} {verb} ({}), {} present{}",
                        event.slug,
                        r.found.values().sum::<usize>(),
                        if dry_run { r.found.values().sum::<usize>() - r.skipped } else { r.downloaded },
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

fn probe(
    root: &Path,
    site: &str,
    start: DateTime<Utc>,
    end: DateTime<Utc>,
    source: Option<Source>,
) -> Result<(), String> {
    let site = site.to_ascii_uppercase();
    let source: Box<dyn ArchiveSource> = match source.map_or_else(|| SourceKind::for_start(start), SourceKind::from) {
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
    let cli = Cli::parse();
    let root = cli.root.unwrap_or_else(default_root);
    let result = match cli.command {
        Command::List => list(&root),
        Command::Fetch { slugs, products, level2, dry_run } => fetch(&root, &slugs, products, level2, dry_run),
        Command::Probe { site, start, end, source } => probe(&root, &site, start, end, source),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("darxen-archive: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::*;

    #[test]
    fn the_command_line_is_consistent() {
        Cli::command().debug_assert();
    }

    #[test]
    fn flags_parse_as_before() {
        let cli = Cli::try_parse_from([
            "darxen-archive",
            "fetch",
            "ian-2022",
            "--root",
            "/a",
            "--products",
            "n0b,N0G",
            "--level2",
            "--dry-run",
        ])
            .unwrap();
        assert_eq!(cli.root, Some(PathBuf::from("/a")));
        let Command::Fetch { slugs, products, level2, dry_run } = cli.command else { panic!("{cli:?}") };
        assert!(level2);
        let n0b_n0g = Products::List(vec!["N0B".into(), "N0G".into()]);
        assert_eq!((slugs, products, dry_run), (vec!["ian-2022".to_owned()], Some(n0b_n0g), true));
        let probe = ["darxen-archive", "probe", "ktbw", "2022-09-28T15:00Z", "2022-09-28T16:00Z", "--source", "gcp"];
        let cli = Cli::try_parse_from(probe)
            .unwrap();
        assert!(matches!(cli.command, Command::Probe { source: Some(Source::Gcp), .. }));
        assert!(Cli::try_parse_from(["darxen-archive", "probe", "KTBW", "soon", "later"]).is_err());
        assert!(Cli::try_parse_from(["darxen-archive", "fetch", "--products", "everything"]).is_err());
    }
}
