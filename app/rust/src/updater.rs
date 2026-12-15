//! The desktop updater behind `api::update`: Velopack on an installed
//! Linux or Windows Darxen, a stub that is always unavailable elsewhere.

/// The feed and packages: the newest published release's assets. darxen.org
/// redirects `/releases/desktop/*` to GitHub's `releases/latest/download/*`
/// (web/site/public/_redirects), so the host can change without a release.
///
/// A build can use another feed, to test updates (app/README.md): set
/// `DARXEN_UPDATE_URL` when building. It's read at compile time only, so
/// nothing at run time (an environment, a launcher) can point a release
/// build somewhere else.
#[cfg_attr(not(any(target_os = "linux", target_os = "windows")), allow(dead_code))]
const FEED_URL: &str = match option_env!("DARXEN_UPDATE_URL") {
    Some(url) => url,
    None => "https://darxen.org/releases/desktop",
};

/// A release's page, linked when Darxen can't replace itself.
#[cfg_attr(not(any(target_os = "linux", target_os = "windows")), allow(dead_code))]
fn release_page(version: &str) -> String {
    format!("https://github.com/darxen/darxen/releases/tag/v{version}")
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
pub(crate) use velopack_impl::*;
#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub(crate) use stub::*;

#[cfg(any(target_os = "linux", target_os = "windows"))]
mod velopack_impl {
    use std::{
        path::Path,
        sync::{mpsc, Mutex, OnceLock, PoisonError},
        thread,
        time::{Duration, SystemTime, UNIX_EPOCH},
    };

    use velopack::{
        sources::{HttpSource, UpdateSource},
        Error, HttpOptions, NetworkError, UpdateCheck, UpdateInfo, UpdateManager, VelopackAsset,
        VelopackAssetFeed,
    };

    use super::{release_page, FEED_URL};
    use crate::api::update::{UpdateState, UpdateStatus};
    use crate::frb_generated::StreamSink;

    /// What a check needs from Velopack (a fake in the tests).
    pub(crate) trait Updater: Sync {
        fn current(&self) -> String;
        fn check(&self) -> Result<UpdateCheck, Error>;
        fn download(&self, update: &UpdateInfo, progress: mpsc::Sender<i16>) -> Result<(), Error>;
        /// Whether applying an update can replace the installed files
        /// without asking for a password.
        fn can_replace(&self) -> bool;
    }

    impl Updater for UpdateManager {
        fn current(&self) -> String {
            self.get_current_version_as_string()
        }

        fn check(&self) -> Result<UpdateCheck, Error> {
            self.check_for_updates()
        }

        fn download(&self, update: &UpdateInfo, progress: mpsc::Sender<i16>) -> Result<(), Error> {
            self.download_updates(update, Some(progress))
        }

        fn can_replace(&self) -> bool {
            // On Linux the update replaces the AppImage: Velopack asks for
            // a password (pkexec) if its folder isn't the user's to write.
            if cfg!(target_os = "linux") {
                std::env::var_os("APPIMAGE")
                    .and_then(|p| Path::new(&p).parent().map(Path::to_path_buf))
                    .is_some_and(|dir| dir_writable(&dir))
            } else {
                true // Windows installs per user, in %LOCALAPPDATA%
            }
        }
    }

    /// Whether a file can be made in `dir`.
    pub(crate) fn dir_writable(dir: &Path) -> bool {
        let probe = dir.join(format!(".darxen-update-probe-{}", std::process::id()));
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&probe) {
            Ok(_) => {
                let _ = std::fs::remove_file(&probe);
                true
            }
            Err(_) => false,
        }
    }

    /// The feed through [`HttpSource`], without the random per-install
    /// "staging" id Velopack adds to every feed request: Darxen doesn't
    /// stage rollouts, and the privacy policy promises no identifiers.
    pub(crate) struct ReleaseFeed {
        feed: HttpSource,
        packages: HttpSource,
    }

    impl ReleaseFeed {
        pub(crate) fn new(url: &str) -> Self {
            let timeout = |ms| HttpOptions { Headers: Vec::new(), TimeoutMilliseconds: ms };
            ReleaseFeed {
                // The feed is small; a full package is tens of megabytes.
                feed: HttpSource::new_with_options(url, timeout(30_000)),
                packages: HttpSource::new_with_options(url, timeout(30 * 60_000)),
            }
        }
    }

    impl UpdateSource for ReleaseFeed {
        fn get_release_feed(
            &self,
            channel: &str,
            app: &velopack::bundle::Manifest,
            _staged_user_id: &str,
        ) -> Result<VelopackAssetFeed, Error> {
            self.feed.get_release_feed(channel, app, "")
        }

        fn download_release_entry(
            &self,
            asset: &VelopackAsset,
            local_file: &Path,
            progress: Option<mpsc::Sender<i16>>,
        ) -> Result<(), Error> {
            self.packages.download_release_entry(asset, local_file, progress)
        }
    }

    struct Shared {
        manager: Option<UpdateManager>,
        state: Mutex<State>,
    }

    struct State {
        status: UpdateStatus,
        sink: Option<StreamSink<UpdateStatus>>,
    }

    fn shared() -> &'static Shared {
        static SHARED: OnceLock<Shared> = OnceLock::new();
        SHARED.get_or_init(|| {
            // Fails unless Darxen was installed by Velopack.
            let manager = UpdateManager::new(ReleaseFeed::new(FEED_URL), None, None).ok();
            let status = match &manager {
                None => UpdateStatus::unavailable(),
                Some(m) => initial_status(&m.current(), m.get_update_pending_restart().as_ref()),
            };
            Shared { manager, state: Mutex::new(State { status, sink: None }) }
        })
    }

    /// At start: [`UpdateState::Ready`] if last session downloaded an
    /// update that wasn't applied, else idle.
    pub(crate) fn initial_status(current: &str, pending: Option<&VelopackAsset>) -> UpdateStatus {
        match pending {
            Some(asset) => ready(current, asset, None),
            None => UpdateStatus::new(UpdateState::Idle, current),
        }
    }

    fn ready(current: &str, asset: &VelopackAsset, checked: Option<i64>) -> UpdateStatus {
        UpdateStatus {
            version: asset.Version.clone(),
            notes: asset.NotesMarkdown.clone(),
            checked_at_epoch: checked,
            ..UpdateStatus::new(UpdateState::Ready, current)
        }
    }

    fn lock(shared: &Shared) -> std::sync::MutexGuard<'_, State> {
        shared.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn publish(shared: &Shared, status: UpdateStatus) {
        publish_locked(&mut lock(shared), status);
    }

    fn publish_locked(state: &mut State, status: UpdateStatus) {
        state.status = status.clone();
        if let Some(sink) = &state.sink {
            if sink.add(status).is_err() {
                state.sink = None; // the Dart stream is gone
            }
        }
    }

    pub(crate) fn status() -> UpdateStatus {
        lock(shared()).status.clone()
    }

    pub(crate) fn watch(sink: StreamSink<UpdateStatus>) {
        let shared = shared();
        let mut state = lock(shared);
        let _ = sink.add(state.status.clone());
        state.sink = Some(sink);
    }

    pub(crate) fn check() {
        let shared = shared();
        let Some(manager) = shared.manager.clone() else { return };
        let last = {
            // Checked and claimed under one lock: a second call sees
            // `Checking` and returns.
            let mut state = lock(shared);
            if !may_check(state.status.state) {
                return;
            }
            let last = state.status.clone();
            let checking = UpdateStatus { state: UpdateState::Checking, message: String::new(), ..last.clone() };
            publish_locked(&mut state, checking);
            last
        };
        thread::spawn(move || run_check(&manager, last, now_epoch(), |s| publish(shared, s)));
    }

    /// Whether a check may start from `state`.
    pub(crate) fn may_check(state: UpdateState) -> bool {
        matches!(state, UpdateState::Idle | UpdateState::Failed | UpdateState::ManualDownload)
    }

    /// One check: reads the feed and, if there's a newer version, downloads
    /// it. Every step goes to `emit`; the last one is never `Checking` or
    /// `Downloading`.
    pub(crate) fn run_check(
        updater: &impl Updater,
        last: UpdateStatus,
        now: i64,
        mut emit: impl FnMut(UpdateStatus),
    ) {
        let current = updater.current();
        let base = UpdateStatus::new(UpdateState::Idle, &current);
        let update = match updater.check() {
            Ok(UpdateCheck::UpdateAvailable(update)) => update,
            Ok(UpdateCheck::NoUpdateAvailable | UpdateCheck::RemoteIsEmpty) => {
                return emit(UpdateStatus { checked_at_epoch: Some(now), ..base });
            }
            Err(e) => {
                return emit(UpdateStatus {
                    state: UpdateState::Failed,
                    message: failure_message(&e),
                    checked_at_epoch: last.checked_at_epoch,
                    ..base
                });
            }
        };
        let target = &update.TargetFullRelease;
        let found = UpdateStatus {
            version: target.Version.clone(),
            notes: target.NotesMarkdown.clone(),
            checked_at_epoch: Some(now),
            ..base
        };
        if !updater.can_replace() {
            return emit(UpdateStatus {
                state: UpdateState::ManualDownload,
                url: release_page(&target.Version),
                ..found
            });
        }
        emit(UpdateStatus { state: UpdateState::Downloading, ..found.clone() });
        let (tx, rx) = mpsc::channel::<i16>();
        let result = thread::scope(|scope| {
            let download = scope.spawn(|| updater.download(&update, tx));
            // Ends when the download drops its sender.
            let mut shown = 0;
            for percent in rx {
                let percent = percent.clamp(0, 100) as u8;
                if percent > shown {
                    shown = percent;
                    emit(UpdateStatus {
                        state: UpdateState::Downloading,
                        percent,
                        ..found.clone()
                    });
                }
            }
            download.join().unwrap_or_else(|_| Err(Error::Other("the download stopped".into())))
        });
        emit(match result {
            Ok(()) => UpdateStatus { state: UpdateState::Ready, percent: 100, ..found },
            Err(e) => UpdateStatus { state: UpdateState::Failed, message: failure_message(&e), ..found },
        });
    }

    /// A failure in a few plain words.
    pub(crate) fn failure_message(e: &Error) -> String {
        match e {
            Error::Network(n) => match n.as_ref() {
                NetworkError::Http(h) => format!("Couldn't reach the update server ({h})"),
                NetworkError::Url(u) => format!("Bad update address ({u})"),
            },
            Error::ChecksumInvalid(..) | Error::SizeInvalid(..) => {
                "The download was damaged. It will be tried again.".to_string()
            }
            Error::Io(io) => format!("Couldn't save the update ({io})"),
            Error::Json(_) => "The update feed couldn't be read".to_string(),
            other => other.to_string(),
        }
    }

    pub(crate) fn restart() -> Result<(), String> {
        let shared = shared();
        let manager = shared.manager.as_ref().ok_or("Updates aren't available in this build")?;
        let pending = manager.get_update_pending_restart().ok_or("No update is ready")?;
        // Velopack's apply_updates_and_restart calls exit() from this
        // worker thread, which tears the GL driver down under Flutter's
        // raster thread (a SIGSEGV on every restart). Instead the updater
        // waits for this process, and the app quits normally.
        manager.wait_exit_then_apply_updates(&pending, false, true, Vec::<String>::new()).map_err(|e| e.to_string())
    }

    fn now_epoch() -> i64 {
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or(Duration::ZERO).as_secs() as i64
    }
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
mod stub {
    use crate::{api::update::UpdateStatus, frb_generated::StreamSink};

    pub(crate) fn status() -> UpdateStatus {
        UpdateStatus::unavailable()
    }

    pub(crate) fn watch(sink: StreamSink<UpdateStatus>) {
        let _ = sink.add(UpdateStatus::unavailable());
    }

    pub(crate) fn check() {}

    pub(crate) fn restart() -> Result<(), String> {
        Err("Updates aren't available on this platform".to_string())
    }
}

#[cfg(all(test, any(target_os = "linux", target_os = "windows")))]
mod tests {
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
        sync::mpsc,
        thread,
    };

    use velopack::{bundle::Manifest, sources::UpdateSource, Error, UpdateCheck, UpdateInfo, VelopackAsset};

    use super::*;
    use crate::api::update::{UpdateState, UpdateStatus};

    fn asset(version: &str, notes: &str) -> VelopackAsset {
        VelopackAsset {
            PackageId: "org.darxen.darxen".into(),
            Version: version.into(),
            Type: "Full".into(),
            FileName: format!("org.darxen.darxen-{version}-linux-full.nupkg"),
            NotesMarkdown: notes.into(),
            ..Default::default()
        }
    }

    struct Fake {
        check: fn() -> Result<UpdateCheck, Error>,
        download: fn(mpsc::Sender<i16>) -> Result<(), Error>,
        writable: bool,
    }

    impl Updater for Fake {
        fn current(&self) -> String {
            "0.1.1".into()
        }
        fn check(&self) -> Result<UpdateCheck, Error> {
            (self.check)()
        }
        fn download(&self, _: &UpdateInfo, progress: mpsc::Sender<i16>) -> Result<(), Error> {
            (self.download)(progress)
        }
        fn can_replace(&self) -> bool {
            self.writable
        }
    }

    fn newer() -> Result<UpdateCheck, Error> {
        Ok(UpdateCheck::UpdateAvailable(Box::new(UpdateInfo {
            TargetFullRelease: asset("0.1.2", "Faster loops."),
            ..Default::default()
        })))
    }

    fn downloads(progress: mpsc::Sender<i16>) -> Result<(), Error> {
        for p in [5, 5, 40, 100] {
            progress.send(p).unwrap();
        }
        Ok(())
    }

    fn run(fake: Fake, last: UpdateStatus) -> Vec<UpdateStatus> {
        let mut seen = Vec::new();
        run_check(&fake, last, 1_000, |s| seen.push(s));
        seen
    }

    fn idle() -> UpdateStatus {
        UpdateStatus { checked_at_epoch: Some(500), ..UpdateStatus::new(UpdateState::Idle, "0.1.1") }
    }

    #[test]
    fn up_to_date_records_the_check() {
        for check in [
            (|| Ok(UpdateCheck::NoUpdateAvailable)) as fn() -> _,
            || Ok(UpdateCheck::RemoteIsEmpty),
        ] {
            let seen = run(Fake { check, download: downloads, writable: true }, idle());
            assert_eq!(
                seen,
                [UpdateStatus { checked_at_epoch: Some(1_000), ..UpdateStatus::new(UpdateState::Idle, "0.1.1") }]
            );
        }
    }

    #[test]
    fn a_newer_version_downloads_then_is_ready() {
        let seen = run(Fake { check: newer, download: downloads, writable: true }, idle());
        let steps: Vec<_> = seen.iter().map(|s| (s.state, s.percent)).collect();
        assert_eq!(
            steps,
            [
                (UpdateState::Downloading, 0),
                (UpdateState::Downloading, 5),
                (UpdateState::Downloading, 40),
                (UpdateState::Downloading, 100),
                (UpdateState::Ready, 100),
            ]
        );
        let last = seen.last().unwrap();
        assert_eq!((last.version.as_str(), last.notes.as_str()), ("0.1.2", "Faster loops."));
        assert_eq!((last.current.as_str(), last.checked_at_epoch), ("0.1.1", Some(1_000)));
    }

    #[test]
    fn a_failed_download_says_why_and_keeps_the_version() {
        let seen = run(
            Fake {
                check: newer,
                download: |_| Err(Error::SizeInvalid("x".into(), 10, 5)),
                writable: true,
            },
            idle(),
        );
        let last = seen.last().unwrap();
        assert_eq!(last.state, UpdateState::Failed);
        assert_eq!(last.version, "0.1.2");
        assert_eq!(last.message, "The download was damaged. It will be tried again.");
    }

    #[test]
    fn a_failed_check_keeps_the_last_check_time() {
        let seen = run(
            Fake {
                // Nothing listens on port 1: a real connection failure.
                check: || {
                    let manifest = Manifest { id: "x".into(), ..Default::default() };
                    ReleaseFeed::new("http://127.0.0.1:1").get_release_feed("linux", &manifest, "")?;
                    unreachable!()
                },
                download: downloads,
                writable: true,
            },
            idle(),
        );
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].state, UpdateState::Failed);
        assert_eq!(seen[0].checked_at_epoch, Some(500));
        assert!(seen[0].message.starts_with("Couldn't reach the update server ("), "{}", seen[0].message);
    }

    #[test]
    fn a_read_only_appimage_folder_links_to_the_release_instead() {
        let seen = run(
            Fake { check: newer, download: |_| panic!("must not download"), writable: false },
            idle(),
        );
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].state, UpdateState::ManualDownload);
        assert_eq!(seen[0].url, "https://github.com/darxen/darxen/releases/tag/v0.1.2");
    }

    #[test]
    fn last_sessions_download_is_ready_at_start() {
        let pending = asset("0.1.2", "Notes");
        let status = initial_status("0.1.1", Some(&pending));
        assert_eq!((status.state, status.version.as_str()), (UpdateState::Ready, "0.1.2"));
        assert_eq!(initial_status("0.1.1", None).state, UpdateState::Idle);
    }

    #[test]
    fn checks_start_only_when_nothing_is_running_or_ready() {
        assert!(may_check(UpdateState::Idle));
        assert!(may_check(UpdateState::Failed));
        assert!(may_check(UpdateState::ManualDownload));
        for busy in [
            UpdateState::Unavailable,
            UpdateState::Checking,
            UpdateState::Downloading,
            UpdateState::Ready,
        ] {
            assert!(!may_check(busy), "{busy:?}");
        }
    }

    #[test]
    fn writable_folders() {
        let dir = tempfile::tempdir().unwrap();
        assert!(dir_writable(dir.path()));
        assert!(!dir_writable(&dir.path().join("missing")));
        assert!(dir.path().read_dir().unwrap().next().is_none(), "probe left behind");
    }

    /// Serves one request: returns the request line, answers `body`.
    fn serve_once(body: &'static str) -> (String, thread::JoinHandle<String>) {
        respond_once(move |_| format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()))
    }

    /// A one-request HTTP server on `127.0.0.1` at `/download`: `respond`
    /// gets the request line and gives the whole response. Joins to the
    /// request line.
    fn respond_once(
        respond: impl FnOnce(&str) -> String + Send + 'static,
    ) -> (String, thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/download", listener.local_addr().unwrap());
        let handle = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut request_line = String::new();
            reader.read_line(&mut request_line).unwrap();
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line.trim().is_empty() {
                    break;
                }
            }
            write!(stream, "{}", respond(&request_line)).unwrap();
            request_line
        });
        (url, handle)
    }

    #[test]
    fn the_feed_request_carries_no_staging_id() {
        let (url, server) = serve_once(r#"{"Assets":[{"PackageId":"org.darxen.darxen","Version":"0.1.2","Type":"Full","FileName":"a.nupkg"}]}"#);
        let manifest = Manifest { id: "org.darxen.darxen".into(), version: "0.1.1".parse().unwrap(), ..Default::default() };
        let feed = ReleaseFeed::new(&url).get_release_feed("linux", &manifest, "c0ffee-staging-id").unwrap();
        assert_eq!(feed.Assets[0].Version, "0.1.2");
        let request = server.join().unwrap();
        assert!(request.starts_with("GET /download/releases.linux.json?"), "{request}");
        assert!(request.contains("&stagingId= HTTP/1.1"), "{request}");
        assert!(!request.contains("c0ffee"), "{request}");
    }

    /// darxen.org redirects the feed to GitHub, which redirects again to
    /// its asset host: requests follow redirects to other hosts.
    #[test]
    fn the_feed_follows_a_redirect_to_another_host() {
        let (target, github) = serve_once(r#"{"Assets":[{"PackageId":"org.darxen.darxen","Version":"0.1.2","Type":"Full","FileName":"a.nupkg"}]}"#);
        let (url, site) = respond_once(move |request| {
            let path = request.split(' ').nth(1).unwrap().trim_start_matches("/download");
            format!("HTTP/1.1 302 Found\r\nLocation: {target}{path}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
        });
        let manifest = Manifest { id: "org.darxen.darxen".into(), version: "0.1.1".parse().unwrap(), ..Default::default() };
        let feed = ReleaseFeed::new(&url).get_release_feed("linux", &manifest, "").unwrap();
        assert_eq!(feed.Assets[0].Version, "0.1.2");
        assert!(site.join().unwrap().starts_with("GET /download/releases.linux.json?"));
        assert!(github.join().unwrap().starts_with("GET /download/releases.linux.json?localVersion=0.1.1"));
    }
}
