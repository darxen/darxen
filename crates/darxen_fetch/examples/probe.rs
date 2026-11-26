//! Times each stage of a cold fetch from tgftp: DNS, connect, login, and
//! each LIST / RETR, then a full first sync through `RadarCache` into an
//! empty cache directory.
//!
//! ```text
//! cargo run --release -p darxen_fetch --example probe -- KTBW N0U
//! ```

use std::{
    net::{TcpStream, ToSocketAddrs},
    ops::ControlFlow,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use darxen_fetch::{
    chrono::{DateTime, Utc},
    listing::RingListing,
    remote::{FtpConfig, FtpRemote, RadarRemote},
    CacheConfig, FetchError, MonitorConfig, RadarCache, RadarMonitor, SourceId,
};
use suppaftp::{types::FileType, FtpStream};

fn ms(d: Duration) -> String {
    format!("{:7.1} ms", d.as_secs_f64() * 1000.0)
}

fn step<T>(label: &str, f: impl FnOnce() -> T) -> T {
    let t = Instant::now();
    let v = f();
    println!("  {:<34} {}", label, ms(t.elapsed()));
    v
}

struct Timed(FtpRemote, Instant);

impl RadarRemote for Timed {
    fn list(&mut self, source: &SourceId, now: DateTime<Utc>) -> Result<RingListing, FetchError> {
        let t = Instant::now();
        let r = self.0.list(source, now);
        println!("  [{}] LIST took {}", ms(self.1.elapsed()), ms(t.elapsed()));
        r
    }
    fn retrieve(&mut self, source: &SourceId, seq: u16) -> Result<Vec<u8>, FetchError> {
        let t = Instant::now();
        let r = self.0.retrieve(source, seq);
        let n = r.as_ref().map_or(0, Vec::len);
        println!("  [{}] RETR sn.{seq:04} {n} B took {}", ms(self.1.elapsed()), ms(t.elapsed()));
        r
    }
    fn release(&mut self) {
        self.0.release();
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let site = args.next().unwrap_or_else(|| "KTBW".into());
    let product = args.next().unwrap_or_else(|| "N0U".into());
    let source = SourceId::new(&site, &product)?;
    let dir = source.remote_dir();
    let config = FtpConfig::default();

    println!("Raw protocol steps ({dir}):");
    let addr = step("DNS", || (config.host.as_str(), config.port).to_socket_addrs())?.next().unwrap();
    let socket = step("TCP connect (control)", || TcpStream::connect_timeout(&addr, config.connect_timeout))?;
    let mut ftp = step("banner", || FtpStream::connect_with_stream(socket))?;
    step("USER/PASS", || ftp.login(config.user.as_str(), config.password.as_str()))?;
    step("TYPE I", || ftp.transfer_type(FileType::Binary))?;
    let lines = step("LIST (PASV + data conn + list)", || ftp.list(Some(&dir)))?;
    step("LIST again", || ftp.list(Some(&dir)))?;
    println!("  ({} lines)", lines.len());
    let path = format!("{dir}sn.last");
    for i in 0..3 {
        let n = step(&format!("RETR sn.last #{i}"), || {
            ftp.retr(&path, |r| {
                let mut b = Vec::new();
                std::io::Read::read_to_end(r, &mut b).map_err(suppaftp::FtpError::ConnectionError)?;
                Ok(b.len())
            })
        })?;
        if i == 0 {
            println!("  ({n} bytes)");
        }
    }
    step("NOOP (control RTT)", || ftp.noop())?;
    let _ = ftp.quit();

    println!("\nFirst sync into an empty cache, 12 frames, via RadarMonitor:");
    let tmp = std::env::temp_dir().join(format!("darxen-probe-{}", std::process::id()));
    let start = Instant::now();
    let cache = Arc::new(RadarCache::new(CacheConfig::new(&tmp), Timed(FtpRemote::new(config), start)));
    let done = Arc::new(Mutex::new(false));
    let d2 = Arc::clone(&done);
    let monitor = RadarMonitor::start(cache, source, MonitorConfig::default(), move |u| {
        println!("  [{}] update: {} frames ({} new)", ms(start.elapsed()), u.frames.len(), u.new_frames);
        if u.frames.len() >= 12 || (u.new_frames == 0 && !u.frames.is_empty()) {
            *d2.lock().unwrap() = true;
            return ControlFlow::Break(());
        }
        ControlFlow::Continue(())
    });
    while !*done.lock().unwrap() && start.elapsed() < Duration::from_secs(120) {
        std::thread::sleep(Duration::from_millis(50));
    }
    monitor.stop();
    let _ = std::fs::remove_dir_all(&tmp);
    Ok(())
}
