//! FFI surface for profiling: switches Rust's span recording
//! (`darxen_perf`) on and hands the recorded events to Dart, which merges
//! them with its own into one trace (`lib/src/perf.dart`).

use flutter_rust_bridge::frb;

/// One event Rust recorded: a span (`dur_us` > 0 or a zero-length span), a
/// moment, or a counter sample.
pub struct PerfEvent {
    /// `span`, `instant` or `counter`.
    pub kind: String,
    /// `net`, `fetch`, `decode`, `map`, `storm`, `volume`.
    pub cat: String,
    pub name: String,
    /// Microseconds since the Unix epoch (Dart's `DateTime` clock).
    pub ts_us: i64,
    pub dur_us: i64,
    /// A counter's value; 0 otherwise.
    pub value: f64,
    /// The recording thread, named in [`perf_thread_names`].
    pub tid: u64,
    /// Details, `key=value`, in recording order.
    pub args: Vec<PerfArg>,
}

pub struct PerfArg {
    pub key: String,
    pub value: String,
}

pub struct PerfThread {
    pub tid: u64,
    pub name: String,
}

/// Switches recording on or off (off by default, unless the
/// `DARXEN_PROFILE` environment variable is set).
#[frb(sync)]
pub fn perf_set_enabled(on: bool) {
    darxen_perf::set_enabled(on);
}

#[frb(sync)]
pub fn perf_enabled() -> bool {
    darxen_perf::enabled()
}

/// Rust's clock, microseconds since the Unix epoch (to check it against
/// Dart's).
#[frb(sync)]
pub fn perf_now_us() -> i64 {
    darxen_perf::now_us()
}

/// Drains the events recorded so far.
#[frb(sync)]
pub fn perf_take_events() -> Vec<PerfEvent> {
    darxen_perf::take_events()
        .into_iter()
        .map(|e| {
            let (kind, value) = match e.kind {
                darxen_perf::EventKind::Span => ("span", 0.0),
                darxen_perf::EventKind::Instant => ("instant", 0.0),
                darxen_perf::EventKind::Counter(v) => ("counter", v),
            };
            PerfEvent {
                kind: kind.to_owned(),
                cat: e.cat.to_owned(),
                name: e.name.into_owned(),
                ts_us: e.ts_us,
                dur_us: e.dur_us,
                value,
                tid: e.tid,
                args: e.args.into_iter().map(|(k, v)| PerfArg { key: k.to_owned(), value: v }).collect(),
            }
        })
        .collect()
}

/// The threads named in events so far.
#[frb(sync)]
pub fn perf_thread_names() -> Vec<PerfThread> {
    darxen_perf::thread_names().into_iter().map(|(tid, name)| PerfThread { tid, name }).collect()
}

/// Events dropped because the buffer was full.
#[frb(sync)]
pub fn perf_dropped_events() -> u64 {
    darxen_perf::dropped_events() as u64
}
