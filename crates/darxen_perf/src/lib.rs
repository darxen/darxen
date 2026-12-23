//! Opt-in timeline spans for profiling Darxen.
//!
//! Recording is off by default. It is switched on by [`set_enabled`] (the
//! app does this when built with `--dart-define=DARXEN_PROFILE=true`) or, on
//! native targets, by the `DARXEN_PROFILE` environment variable (any value
//! but empty or `0`). While off, [`span`] costs one relaxed atomic load and
//! allocates nothing.
//!
//! Events are kept in memory (at most [`MAX_EVENTS`]; later ones are counted
//! in [`dropped_events`] and discarded) until [`take_events`] drains them.
//! Timestamps are microseconds since the Unix epoch, the clock Dart's
//! `DateTime.now()` reads, so the app can merge Rust's events with its own on
//! one timeline. [`chrome_trace_json`] writes them in the Chrome trace event
//! format, which `ui.perfetto.dev` and `chrome://tracing` open.
//!
//! Categories in use: `net` (one request to a data server), `fetch` (cache
//! syncs and monitor polls), `decode` (file to texture bytes), `map` (overlay
//! projection), `storm`, `volume`.

use std::{
    borrow::Cow,
    cell::Cell,
    fmt::{Display, Write as _},
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicU8, AtomicU64, AtomicUsize, Ordering},
    },
};

/// Events held before new ones are dropped (about 100 MB at worst).
pub const MAX_EVENTS: usize = 500_000;

const UNKNOWN: u8 = 0;
const OFF: u8 = 1;
const ON: u8 = 2;

static STATE: AtomicU8 = AtomicU8::new(UNKNOWN);
static EVENTS: Mutex<Vec<Event>> = Mutex::new(Vec::new());
static DROPPED: AtomicUsize = AtomicUsize::new(0);
static NEXT_TID: AtomicU64 = AtomicU64::new(1);
static THREADS: Mutex<Vec<(u64, String)>> = Mutex::new(Vec::new());

/// Whether events are being recorded.
#[inline]
pub fn enabled() -> bool {
    match STATE.load(Ordering::Relaxed) {
        ON => true,
        OFF => false,
        _ => init_from_env(),
    }
}

#[cold]
fn init_from_env() -> bool {
    let on = !cfg!(target_arch = "wasm32") && std::env::var("DARXEN_PROFILE").is_ok_and(|v| !v.is_empty() && v != "0");
    // A `set_enabled` that raced us wins.
    let _ = STATE.compare_exchange(UNKNOWN, if on { ON } else { OFF }, Ordering::Relaxed, Ordering::Relaxed);
    STATE.load(Ordering::Relaxed) == ON
}

/// Switches recording on or off. Events already recorded are kept.
pub fn set_enabled(on: bool) {
    STATE.store(if on { ON } else { OFF }, Ordering::Relaxed);
}

/// Microseconds since the Unix epoch.
pub fn now_us() -> i64 {
    #[cfg(target_arch = "wasm32")]
    use web_time::{SystemTime, UNIX_EPOCH};
    #[cfg(not(target_arch = "wasm32"))]
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_micros() as i64)
}

/// What an [`Event`] records.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum EventKind {
    /// Work that took [`Event::dur_us`].
    Span,
    /// A moment.
    Instant,
    /// A sampled value.
    Counter(f64),
}

/// One recorded event.
#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    pub kind: EventKind,
    /// `net`, `fetch`, `decode`, ...
    pub cat: &'static str,
    pub name: Cow<'static, str>,
    /// Start, microseconds since the Unix epoch.
    pub ts_us: i64,
    /// Length of a span, microseconds; 0 otherwise.
    pub dur_us: i64,
    /// The recording thread ([`thread_names`]).
    pub tid: u64,
    /// Details as `key`, `value` pairs.
    pub args: Vec<(&'static str, String)>,
}

thread_local! {
    static TID: Cell<u64> = const { Cell::new(0) };
}

fn tid() -> u64 {
    TID.with(|tid| {
        if tid.get() == 0 {
            let id = NEXT_TID.fetch_add(1, Ordering::Relaxed);
            let name = std::thread::current().name().map_or_else(|| format!("rust-{id}"), str::to_owned);
            THREADS.lock().unwrap_or_else(PoisonError::into_inner).push((id, name));
            tid.set(id);
        }
        tid.get()
    })
}

fn record(event: Event) {
    let mut events = EVENTS.lock().unwrap_or_else(PoisonError::into_inner);
    if events.len() < MAX_EVENTS {
        events.push(event);
    } else {
        DROPPED.fetch_add(1, Ordering::Relaxed);
    }
}

/// A span in progress, recorded when dropped. Inert when recording is off.
#[must_use = "a span measures until it is dropped"]
pub struct Span(Option<Box<Event>>);

impl Span {
    /// Adds a detail (formatted only while recording).
    pub fn arg(&mut self, key: &'static str, value: impl Display) {
        if let Some(event) = &mut self.0 {
            event.args.push((key, value.to_string()));
        }
    }

    /// [`Span::arg`], by value.
    pub fn with(mut self, key: &'static str, value: impl Display) -> Self {
        self.arg(key, value);
        self
    }

    /// Whether this span is being recorded (to skip costly details).
    pub fn recording(&self) -> bool {
        self.0.is_some()
    }
}

impl Drop for Span {
    fn drop(&mut self) {
        if let Some(mut event) = self.0.take() {
            event.dur_us = now_us() - event.ts_us;
            record(*event);
        }
    }
}

/// Starts a span of `cat` work called `name`, ending when the result drops.
#[inline]
pub fn span(cat: &'static str, name: impl Into<Cow<'static, str>>) -> Span {
    if !enabled() {
        return Span(None);
    }
    Span(Some(Box::new(Event { kind: EventKind::Span, cat, name: name.into(), ts_us: now_us(), dur_us: 0, tid: tid(), args: Vec::new() })))
}

/// Records a moment, with details.
pub fn instant(cat: &'static str, name: impl Into<Cow<'static, str>>, args: &[(&'static str, &dyn Display)]) {
    if !enabled() {
        return;
    }
    let args = args.iter().map(|(k, v)| (*k, v.to_string())).collect();
    record(Event { kind: EventKind::Instant, cat, name: name.into(), ts_us: now_us(), dur_us: 0, tid: tid(), args });
}

/// Records a sampled value.
pub fn counter(cat: &'static str, name: impl Into<Cow<'static, str>>, value: f64) {
    if !enabled() {
        return;
    }
    record(Event { kind: EventKind::Counter(value), cat, name: name.into(), ts_us: now_us(), dur_us: 0, tid: tid(), args: Vec::new() });
}

/// Drains the recorded events, oldest first.
pub fn take_events() -> Vec<Event> {
    std::mem::take(&mut *EVENTS.lock().unwrap_or_else(PoisonError::into_inner))
}

/// Events discarded because [`MAX_EVENTS`] were held.
pub fn dropped_events() -> usize {
    DROPPED.load(Ordering::Relaxed)
}

/// The recording threads' ids and names.
pub fn thread_names() -> Vec<(u64, String)> {
    THREADS.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

/// `events` as a Chrome trace (`{"traceEvents": [...]}`), all in process
/// `pid`, with thread names.
pub fn chrome_trace_json(events: &[Event], pid: u32) -> String {
    let mut out = String::from("{\"traceEvents\":[\n");
    let mut first = true;
    let mut push = |line: String| {
        if !std::mem::take(&mut first) {
            out.push_str(",\n");
        }
        out.push_str(&line);
    };
    for (tid, name) in thread_names() {
        push(format!(r#"{{"ph":"M","name":"thread_name","pid":{pid},"tid":{tid},"args":{{"name":{}}}}}"#, json(&name)));
    }
    for e in events {
        let mut line = format!(r#"{{"cat":{},"name":{},"pid":{pid},"tid":{},"ts":{}"#, json(e.cat), json(&e.name), e.tid, e.ts_us);
        match e.kind {
            EventKind::Span => {
                let _ = write!(line, r#","ph":"X","dur":{}"#, e.dur_us);
            }
            EventKind::Instant => line.push_str(r#","ph":"i","s":"t""#),
            EventKind::Counter(value) => {
                let _ = write!(line, r#","ph":"C","args":{{"value":{value}}}}}"#);
                push(line);
                continue;
            }
        }
        if !e.args.is_empty() {
            line.push_str(",\"args\":{");
            for (i, (k, v)) in e.args.iter().enumerate() {
                let _ = write!(line, "{}{}:{}", if i == 0 { "" } else { "," }, json(k), json(v));
            }
            line.push('}');
        }
        line.push('}');
        push(line);
    }
    out.push_str("\n]}\n");
    out
}

fn json(s: &str) -> String {
    serde_json::to_string(s).expect("a string serialises")
}

#[cfg(test)]
mod tests {
    use super::*;

    // One test: the state is process-wide.
    #[test]
    fn records_only_while_enabled_and_writes_a_chrome_trace() {
        set_enabled(false);
        drop(span("decode", "off").with("k", 1));
        instant("net", "off", &[]);
        assert!(take_events().is_empty());

        set_enabled(true);
        {
            let mut s = span("decode", "parse");
            s.arg("bytes", 1234);
            assert!(s.recording());
        }
        instant("net", "GET", &[("url", &"https://x/\"q\"")]);
        counter("mem", "rss_mb", 12.5);
        set_enabled(false);
        let events = take_events();
        assert_eq!(events.len(), 3);
        assert_eq!(events[0].kind, EventKind::Span);
        assert_eq!(events[0].args, vec![("bytes", "1234".to_owned())]);
        assert!(events[0].ts_us > 1_600_000_000_000_000);
        let trace: serde_json::Value = serde_json::from_str(&chrome_trace_json(&events, 7)).unwrap();
        let list = trace["traceEvents"].as_array().unwrap();
        assert!(list.iter().any(|e| e["ph"] == "M"));
        assert!(list.iter().any(|e| e["ph"] == "X" && e["name"] == "parse" && e["args"]["bytes"] == "1234"));
        assert!(list.iter().any(|e| e["ph"] == "i" && e["args"]["url"] == "https://x/\"q\""));
        assert!(list.iter().any(|e| e["ph"] == "C" && e["args"]["value"] == 12.5));
    }
}
