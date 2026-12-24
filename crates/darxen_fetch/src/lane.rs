//! [`Lane`]: a server's connections, shared by every source fetched over them.

use std::{
    ops::{Deref, DerefMut},
    sync::{Condvar, Mutex, MutexGuard, PoisonError},
};

use crate::remote::RadarRemote;

/// Requests a lane leaves room for when it can make several at once: a
/// backfill never takes the last ones, so a newest scan has one to go out on.
const KEPT_FOR_NEWEST: usize = 2;

/// What a request is for: who goes first when several sources want the same
/// connections.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Priority {
    /// A listing, or a source's newest scan: someone may be looking at an
    /// old picture, or none, until it is here.
    Newest,
    /// An older scan of a loop.
    Backfill,
}

impl Priority {
    fn name(self) -> &'static str {
        match self {
            Priority::Newest => "newest",
            Priority::Backfill => "backfill",
        }
    }
}

/// A remote's handles, each taken for a single request rather than a whole
/// sync, so one slow request holds up only its own source. As many are out
/// at once as the remote can use ([`RadarRemote::max_requests`]); with one,
/// a source's backfill lets another source's newest scan through between two
/// files.
pub(crate) struct Lane<R> {
    state: Mutex<State<R>>,
    /// Signalled when a request ends or stops waiting.
    changed: Condvar,
}

struct State<R> {
    /// Handles not in use.
    free: Vec<R>,
    in_use: usize,
    /// [`Priority::Newest`] requests waiting.
    newest: usize,
    /// Syncs under way ([`Lane::enter`]).
    syncs: usize,
}

impl<R: RadarRemote> State<R> {
    /// A handle for a request of `priority`, if it may go now.
    fn take(&mut self, priority: Priority) -> Option<R> {
        let limit = (self.free.len() + self.in_use).min(self.free.last()?.max_requests());
        let limit = match priority {
            Priority::Newest => limit,
            Priority::Backfill if self.newest > 0 => 0,
            Priority::Backfill => limit.saturating_sub(KEPT_FOR_NEWEST).max(1),
        };
        if self.in_use >= limit {
            return None;
        }
        self.in_use += 1;
        self.free.pop()
    }
}

/// A sync in progress on a [`Lane`], which keeps its connections open.
pub(crate) struct LaneUse<'a, R>(&'a Lane<R>);

impl<R> Drop for LaneUse<'_, R> {
    fn drop(&mut self) {
        self.0.state().syncs -= 1;
    }
}

/// A handle on the remote, for one request; given back when dropped.
pub(crate) struct LaneRemote<'a, R> {
    lane: &'a Lane<R>,
    /// `Some` until dropped.
    remote: Option<R>,
}

impl<R> Deref for LaneRemote<'_, R> {
    type Target = R;
    fn deref(&self) -> &R {
        self.remote.as_ref().expect("held until dropped")
    }
}

impl<R> DerefMut for LaneRemote<'_, R> {
    fn deref_mut(&mut self) -> &mut R {
        self.remote.as_mut().expect("held until dropped")
    }
}

impl<R> Drop for LaneRemote<'_, R> {
    fn drop(&mut self) {
        let mut state = self.lane.state();
        state.in_use -= 1;
        state.free.extend(self.remote.take());
        drop(state);
        self.lane.changed.notify_all();
    }
}

impl<R> Lane<R> {
    /// One request at a time.
    pub(crate) fn new(remote: R) -> Self {
        Self::pool(vec![remote])
    }

    /// Up to one request at a time per handle; they share the remote's state.
    pub(crate) fn pool(handles: Vec<R>) -> Self {
        Lane { state: Mutex::new(State { free: handles, in_use: 0, newest: 0, syncs: 0 }), changed: Condvar::new() }
    }

    fn state(&self) -> MutexGuard<'_, State<R>> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Marks a sync as under way until the guard is dropped.
    pub(crate) fn enter(&self) -> LaneUse<'_, R> {
        self.state().syncs += 1;
        LaneUse(self)
    }
}

impl<R: RadarRemote> Lane<R> {
    /// Backfill requests that could be out at once, if nothing else was.
    pub(crate) fn backfills(&self) -> usize {
        let state = self.state();
        (state.free.len() + state.in_use).saturating_sub(KEPT_FOR_NEWEST).max(1)
    }

    /// The remote, for one request; drop the guard after it.
    pub(crate) fn acquire(&self, priority: Priority) -> LaneRemote<'_, R> {
        let _wait = darxen_perf::span("fetch", "remote.lock").with("priority", priority.name());
        let mut state = self.state();
        if priority == Priority::Newest {
            state.newest += 1;
        }
        let remote = loop {
            if let Some(remote) = state.take(priority) {
                break remote;
            }
            state = self.changed.wait(state).unwrap_or_else(PoisonError::into_inner);
        };
        if priority == Priority::Newest {
            state.newest -= 1;
            // A backfill may have been waiting only for this one to go.
            self.changed.notify_all();
        }
        drop(state);
        LaneRemote { lane: self, remote: Some(remote) }
    }

    /// Closes the remote's connections, unless a sync is using them (that
    /// source closes them when its own next poll is far enough away).
    pub(crate) fn release(&self) {
        if self.state().syncs == 0 {
            self.acquire(Priority::Newest).release();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        sync::{mpsc, Arc},
        thread,
        time::Duration,
    };

    use super::*;
    use crate::remote::FakeRemote;

    #[test]
    fn a_newest_request_goes_before_a_waiting_backfill() {
        let lane = Arc::new(Lane::new(FakeRemote::new()));
        let (tx, rx) = mpsc::channel();
        let held = lane.acquire(Priority::Backfill);
        let spawn = |priority: Priority| {
            let (lane, tx) = (Arc::clone(&lane), tx.clone());
            thread::spawn(move || {
                let _remote = lane.acquire(priority);
                tx.send(priority).unwrap();
            })
        };
        let newest = spawn(Priority::Newest);
        while lane.state().newest == 0 {
            thread::sleep(Duration::from_millis(1));
        }
        let backfill = spawn(Priority::Backfill);
        drop(held);
        assert_eq!((rx.recv().unwrap(), rx.recv().unwrap()), (Priority::Newest, Priority::Backfill));
        newest.join().unwrap();
        backfill.join().unwrap();
    }

    #[test]
    fn a_slow_request_holds_up_no_other_source() {
        let remote = FakeRemote::new();
        remote.set_max_requests(4);
        let lane = Lane::pool(vec![remote.clone(); 4]);
        let slow = [lane.acquire(Priority::Backfill), lane.acquire(Priority::Backfill)];
        assert!(lane.state().take(Priority::Backfill).is_none(), "two are kept for newest scans");
        let newest = [lane.acquire(Priority::Newest), lane.acquire(Priority::Newest)];
        assert!(lane.state().take(Priority::Newest).is_none(), "all four are out");
        drop(newest);
        drop(slow);
        let state = lane.state();
        assert_eq!((state.free.len(), state.in_use), (4, 0));
    }

    #[test]
    fn a_remote_that_falls_back_to_one_connection_gets_one_request() {
        let remote = FakeRemote::new();
        remote.set_max_requests(4);
        let lane = Lane::pool(vec![remote.clone(); 4]);
        remote.set_max_requests(1); // HTTPS went down: FTP has one session
        let held = lane.acquire(Priority::Backfill);
        assert!(lane.state().take(Priority::Newest).is_none());
        drop(held);
        assert!(lane.state().take(Priority::Backfill).is_some(), "one at a time still backfills");
    }

    #[test]
    fn the_connection_stays_open_while_a_sync_uses_it() {
        let remote = FakeRemote::new();
        let lane = Lane::new(remote.clone());
        let sync = lane.enter();
        lane.release();
        assert_eq!(remote.release_count(), 0);
        drop(sync);
        lane.release();
        assert_eq!(remote.release_count(), 1);
    }
}
