//! Desktop self-updates (Velopack), for `app/lib/src/updates.dart`.
//!
//! An installed Linux or Windows Darxen checks the release feed on GitHub,
//! downloads a newer version in the background and says it is
//! [`UpdateState::Ready`]: Velopack's startup hook (`desktop.rs`) applies
//! it the next time Darxen starts, or [`restart_to_update`] does now.
//!
//! Everywhere else (Android, the web, `flutter run`, a plain bundle) the
//! status is [`UpdateState::Unavailable`] and nothing is ever fetched, so
//! the Dart side needs no platform checks.

use flutter_rust_bridge::frb;

use crate::{frb_generated::StreamSink, updater as imp};

/// Where the updater is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateState {
    /// Not an installed desktop build: no updates.
    Unavailable,
    /// Up to date, or not checked yet ([`UpdateStatus::checked_at_epoch`]).
    Idle,
    /// Reading the release feed.
    Checking,
    /// Downloading [`UpdateStatus::version`].
    Downloading,
    /// [`UpdateStatus::version`] is downloaded and starts next time.
    Ready,
    /// [`UpdateStatus::version`] is out, but Darxen can't replace its own
    /// file (a Linux AppImage in a folder the user can't write to): the
    /// user downloads it from [`UpdateStatus::url`].
    ManualDownload,
    /// The last check or download failed ([`UpdateStatus::message`]).
    Failed,
}

/// The updater's state and what goes with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateStatus {
    pub state: UpdateState,
    /// The installed version, `0.1.1`; empty when unavailable.
    pub current: String,
    /// The newer version, when there is one.
    pub version: String,
    /// Download progress, 0–100.
    pub percent: u8,
    /// The newer version's release notes (Markdown), when known.
    pub notes: String,
    /// Its release page, for [`UpdateState::ManualDownload`].
    pub url: String,
    /// What went wrong, for [`UpdateState::Failed`].
    pub message: String,
    /// When the feed was last read, Unix seconds.
    pub checked_at_epoch: Option<i64>,
}

#[frb(ignore)]
impl UpdateStatus {
    pub(crate) fn new(state: UpdateState, current: &str) -> Self {
        UpdateStatus {
            state,
            current: current.to_string(),
            version: String::new(),
            percent: 0,
            notes: String::new(),
            url: String::new(),
            message: String::new(),
            checked_at_epoch: None,
        }
    }

    pub(crate) fn unavailable() -> Self {
        Self::new(UpdateState::Unavailable, "")
    }
}

/// The updater's status now.
#[frb(sync)]
pub fn update_status() -> UpdateStatus {
    imp::status()
}

/// Streams every status change. Subscribing again replaces the previous
/// stream.
pub fn watch_updates(sink: StreamSink<UpdateStatus>) {
    imp::watch(sink);
}

/// Checks the feed in the background and downloads a newer version. Does
/// nothing while a check or download is running, once an update is ready,
/// or when updates are unavailable.
#[frb(sync)]
pub fn check_for_updates() {
    imp::check();
}

/// Starts the updater, which waits for Darxen to quit, applies the
/// downloaded update and starts the new version. The caller quits the app
/// next. Fails when nothing is ready or the updater wouldn't start.
pub fn restart_to_update() -> Result<(), String> {
    imp::restart()
}
