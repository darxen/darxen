
# Completed

## Live site monitoring and frame history
- **Goal**: A `live://` source keeps a rolling window of the newest N scans (default 12) synced in the background. It polls about once per volume scan, follows the NWS server rules, and the Flutter app refreshes itself to the newest frame with a small status chip. This is the data layer that animation, scrubbing and GIF export will build on.
- **Crate / File Targets**:
  - `crates/darxen_fetch/src/monitor.rs` (new): `PollSchedule`, `MonitorConfig`, `MonitorUpdate`, `RadarMonitor`. Re-export them from `src/lib.rs`.
  - `crates/darxen_fetch/src/remote.rs`: add `RadarRemote::release()` (also forwarded by the `Box<R>` impl). `FakeRemote` counts releases (`release_count()`).
  - `crates/darxen_fetch/src/remote/ftp.rs`: implement `release()` by closing the session (same path as `FtpRemote::disconnect`).
  - `crates/darxen_fetch/src/radar_cache.rs`: add `RadarCache::release_remote(&self)`, which takes the remote lock and calls `release()`.
  - `crates/darxen_fetch/tests/monitor_test.rs` (new) and `crates/darxen_fetch/examples/watch.rs` (new).
  - `app/rust/src/api/live.rs` (new) and `app/rust/src/api.rs` (`pub mod live;`). Then regenerate the bindings (`app/lib/src/rust/api/live.dart`).
  - `app/lib/widgets/live_radar.dart` (new): `LiveRadarController`, `LiveRadarViewport`, `LiveStatusChip`.
  - `app/lib/main.dart`: route `live://` sources through `LiveRadarViewport`.
  - `app/test/live_radar_controller_test.dart` (new).
- **Technical Design**:
  - **`PollSchedule`** (pure, no I/O; all fields `pub` with defaults). `next_delay(now, frames: &[CachedFrame], state) -> Duration`, where `state` holds the consecutive error count and whether the window still needs backfill. Rules, in order:
    1. **Backfill.** If the window has fewer than `frame_count` frames, and the last sync downloaded `max_files_per_sync` files (so the server may have more), return 0. The FTP transfer pacing spaces the requests. Stop backfilling once a listed sync downloads fewer than that limit (the server has no more), so a short ring can't cause a busy loop.
    2. **Errors.** After a failed sync, back off `60 s × 2^(errors-1)`, capped at 10 min.
    3. **Cadence.** `cadence` is the median gap between `scan_time`s over the last ≤ 6 frames, clamped to **[1 min, 12 min]**, or 5 min with fewer than 2 frames. Use `scan_time` here: it has second resolution, and `ftp_mtime` is truncated to the minute. TDWR sites such as TTPA scan about once a minute in precipitation mode, so the floor must stay at 1 min.
    4. **Expected arrival.** `expected = newest.ftp_mtime + cadence + 60 s`. The 60 s covers the minute truncation of the mtime. If `expected` is in the future, wait `max(expected - now, cache.min_recheck_interval)`. Polling sooner is pointless because `sync` would skip the listing anyway.
    5. **Overdue.** Once `expected` has passed, poll every 60 s while overdue by less than `2 × cadence`, then every 2 min (the radar is probably down or in maintenance).
    6. **Empty.** With no frames at all, poll every 2 min.
  - **Connection etiquette.** After each poll, if the next delay is ≥ `release_after` (default 3 min, safely below the NWS 5-minute idle limit), call `cache.release_remote()` before sleeping. Fast TDWR cadences therefore keep the connection warm, and slow WSR-88D cadences drop it. `RadarMonitor` also releases the connection when it stops. The shared `FtpRemote` is serialized, so a release by one monitor only makes another reconnect on its next transfer. Never open a second connection.
  - **`RadarMonitor`** (one plain `std::thread` per watched source; no tokio):
    - `start<R: RadarRemote + 'static>(cache: Arc<RadarCache<R>>, source: SourceId, config: MonitorConfig, on_update: impl FnMut(MonitorUpdate) -> ControlFlow<()> + Send + 'static) -> RadarMonitor`.
    - `MonitorConfig { frame_count: usize /* default 12 */, schedule: PollSchedule }`. `frame_count` is capped at `cache.config().max_frames_per_product` (60 today).
    - The thread first emits an update built from `cache.cached_frames()` with no network access, so offline starts and restarts show data at once. Then it loops: `cache.sync(&source, frame_count)` → emit an update → compute `next_delay` → wait on a `Condvar` with `wait_timeout`.
    - `poll_now(&self)` and `set_frame_count(&self, n)` set a flag and notify the `Condvar`. Growing `n` triggers an immediate backfill (rule 1), and shrinking it trims the next update.
    - `stop(self)` and `Drop` set the stop flag, notify, and join the thread.
    - If `on_update` returns `Break` (e.g. the Dart stream closed), the thread exits.
    - `MonitorUpdate { frames: Vec<CachedFrame> /* window, oldest first */, new_frames: usize, listed_at: Option<DateTime<Utc>>, next_check: DateTime<Utc>, offline: bool, errors: Vec<String> }`. `offline` means the sync fell back to cached frames because of a remote error. Emit after every poll, because the status chip shows `next_check`.
  - **Bridge `api/live.rs`:**
    - `#[frb(opaque)] pub struct LiveWatch { monitor: Mutex<Option<RadarMonitor>> }`
    - `LiveWatch::start(uri: String, frame_count: u32, sink: StreamSink<LiveUpdate>) -> Result<LiveWatch, String>`. It parses with `SourceId::parse_live_uri`, uses the existing `live_cache()`, and maps a failed `sink.add` to `ControlFlow::Break`. If FRB 2.13 won't return a value from a function that takes a `StreamSink`, split it into `LiveWatch::new(uri, frame_count)` plus `watch.subscribe(sink)`.
    - Sync methods: `poll_now(&self)`, `set_frame_count(&self, n: u32)`, `stop(&self)`.
    - `pub struct LiveFrameInfo { path: String, scan_time_epoch: i64, seq: u16 }`.
    - `pub struct LiveUpdate { site: String, product: String, frames: Vec<LiveFrameInfo>, new_frames: u32, listed_at_epoch: Option<i64>, next_check_epoch: i64, offline: bool, error: Option<String> }`.
    - Updates carry no decoded data. Dart loads frames with the existing `parse_radar_file(path)` on the cache path.
    - A watch keeps the `RadarCache` it started with, even if `set_radar_cache_dir` swaps the global cache later.
  - **Dart `LiveRadarController extends ChangeNotifier`:**
    - It takes a `Stream<LiveUpdate>` plus `void Function()? onDispose`, so tests can feed a `StreamController` without FFI. A `LiveRadarController.live(uri, {frameCount = 12})` factory wires up `LiveWatch.start`.
    - State: `frames`, `selectedIndex`, `followLatest` (default true), `lastUpdate`, and a getter `selectedPath`.
    - On each update: if `followLatest`, select the last frame. Otherwise re-find the selected frame by path in the new window, and clamp to 0 if it dropped out.
    - `select(i)` sets `followLatest = (i == frames.length - 1)`.
    - `dispose()` stops the watch.
    - It doesn't preload GPU textures (that belongs to the animation spec).
  - **`LiveRadarViewport`**: a `Stack` of `RadarViewport(filePath: controller.selectedPath)` and a top-left `LiveStatusChip`. `RadarViewport` already keeps the pan/zoom transform when `filePath` changes, and `RadarView` keeps the old sweep on screen until the new one is uploaded, so refreshes don't flicker. Before the first frame arrives, show "Loading KTBW N0Q…".
  - **`LiveStatusChip`**: one line of text, `KTBW N0Q · 14:32Z · next 14:38Z`. Times are the UTC scan time of the selected frame and `next_check_epoch`. It shows `· offline (cached)` when `offline` is set, and the error text in the error color when there are no frames. The metadata overlay spec will replace it later.
  - **Known limit**: the history is bounded by the cache's `max_frames_per_product` (60) and by the server's 251-slot ring (about 4 h at 1-min TDWR cadence, about 20 h at 5 min). Longer history is a separate Planning item.
- **Verification / Done Criteria**:
  - `cargo test -p darxen_fetch`: unit tests in `monitor.rs` cover `PollSchedule` with synthetic frames for each rule: backfill (and its termination when the ring is short), error backoff and cap, a 1-min TDWR cadence, a 5-min cadence, a 10-min clear-air cadence, overdue/stale handling, the `min_recheck_interval` floor, and release only when the delay ≥ `release_after`.
  - `tests/monitor_test.rs` uses `FakeRemote` with a fake `Clock` and a long schedule, driving polls with `poll_now()` and receiving updates on an `mpsc` channel. It checks:
    - the cache-only first update;
    - backfill reaching 12 frames from a 20-file ring across at least 2 syncs when `max_files_per_sync = 5`;
    - a new pushed file showing up with `new_frames == 1`;
    - `set_frame_count(4)` trimming the window;
    - going offline → `offline == true` with cached frames kept;
    - `stop()` joining promptly and calling `release()`;
    - `Break` from the callback ending the thread.
  - `cargo test --workspace` and `cargo clippy --workspace --all-targets` are clean.
  - Manual check: `cargo run -p darxen_fetch --example watch -- KTBW N0Q 12` prints the window size, the newest scan time, `next_check` and any errors for each update. Over about 15 min it shows a single `LIST` per new scan and no reconnect storms. The example logs a line for each listing and release. Repeat with `TTPA` (a TDWR) during precipitation if one is available, and confirm the connection stays open between 1-min polls.
  - `flutter_rust_bridge_codegen generate` succeeds. `flutter test` passes, with `live_radar_controller_test.dart` covering follow-latest, pinned selection surviving an update, a pinned frame dropping out of the window, and `dispose` calling `onDispose`.
  - GUI check: `flutter run -d linux --dart-define=RADAR_FILE=live://KTBW/N0Q` shows the newest scan and the status chip, then advances on its own when the next scan arrives, without resetting pan/zoom. After a restart with the network off, it shows the cached frames immediately with `offline (cached)`.
- **Completed 2026-11-19.** Implementation notes:
  - `darxen_fetch::monitor` (private module; `RadarMonitor`, `MonitorConfig`, `MonitorUpdate`, `PollSchedule` and `PollState` are re-exported at the crate root). The rules apply in the order backfill → errors → empty → expected arrival → overdue. The cadence is the median of positive scan-time gaps. The monitor raises `PollSchedule::min_recheck_interval` to the cache's own interval. Waits are measured from the start of each poll, so `next_check` holds however long the downloads take. A poll counts as failed when the server was unreachable (offline fallback), or when nothing downloaded and a remote error occurred.
  - `RadarRemote::release()`: `FtpRemote` closes its session, and `FakeRemote::release_count()` counts calls. New `RadarCache` methods: `release_remote()` and `now()` (the cache's clock).
  - Bridge: FRB stream functions cannot return a value, so the API is split into `LiveWatch::new(uri, frame_count)` (sync; it validates the URI and captures the current cache) and `subscribe(sink) -> Stream<LiveUpdate>`. `stop()` joins the monitor thread in the background so the Dart thread never blocks on an in-flight FTP request. `LiveUpdate.product` keeps the URI's spelling (`N0Q`).
  - Flutter: `LiveRadarController` / `LiveRadarViewport` / `LiveStatusChip` in `app/lib/widgets/live_radar.dart`. `main.dart` routes `live://` sources through `LiveRadarHome`.
  - Verified with `cargo test --workspace` (126 tests), clippy, `flutter analyze`, `flutter test` (32) and `flutter test integration_test -d linux` (18).
    - Live: KTBW N0Q for 15 min, with SAILS cycling the 0.5° scan every ~2.8 min. There were 7 `LIST`s for 6 new scans, one `RETR` per scan, and the connection was released only before the one wait of 3 min or more.
    - TTPA TR0 was in clear air (~6 min cadence), so it showed one poll per scan and a release. The 1-min precipitation case is covered only by unit tests.
    - The GUI check (`flutter run -d linux --dart-define=RADAR_FILE=live://KTBW/N0Q`) has not been done yet.
