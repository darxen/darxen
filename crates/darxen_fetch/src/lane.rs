//! [`Lane`]: one server connection shared by every source fetched over it.

use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

use crate::remote::RadarRemote;

/// What a request is for: who goes first when several sources want the same
/// connection.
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

/// A remote that makes one request at a time, taken for a single request
/// rather than a whole sync: a source's backfill lets another source's
/// newest scan through between two files.
pub(crate) struct Lane<R> {
    remote: Mutex<R>,
    waiting: Mutex<Waiting>,
    /// Signalled when no [`Priority::Newest`] request is waiting any more.
    clear: Condvar,
}

#[derive(Default)]
struct Waiting {
    /// [`Priority::Newest`] requests waiting for the remote.
    newest: usize,
    /// Syncs under way ([`Lane::enter`]).
    syncs: usize,
}

/// A sync in progress on a [`Lane`], which keeps its connection open.
pub(crate) struct LaneUse<'a, R>(&'a Lane<R>);

impl<R> Drop for LaneUse<'_, R> {
    fn drop(&mut self) {
        self.0.waiting().syncs -= 1;
    }
}

impl<R> Lane<R> {
    pub(crate) fn new(remote: R) -> Self {
        Lane { remote: Mutex::new(remote), waiting: Mutex::default(), clear: Condvar::new() }
    }

    fn waiting(&self) -> MutexGuard<'_, Waiting> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Marks a sync as under way until the guard is dropped.
    pub(crate) fn enter(&self) -> LaneUse<'_, R> {
        self.waiting().syncs += 1;
        LaneUse(self)
    }

    /// The remote, for one request; drop the guard after it.
    pub(crate) fn acquire(&self, priority: Priority) -> MutexGuard<'_, R> {
        let _wait = darxen_perf::span("fetch", "remote.lock").with("priority", priority.name());
        match priority {
            Priority::Newest => {
                self.waiting().newest += 1;
                let remote = self.remote.lock().unwrap_or_else(PoisonError::into_inner);
                let mut waiting = self.waiting();
                waiting.newest -= 1;
                if waiting.newest == 0 {
                    self.clear.notify_all();
                }
                remote
            }
            Priority::Backfill => {
                let waiting = self.waiting();
                drop(self.clear.wait_while(waiting, |w| w.newest > 0).unwrap_or_else(PoisonError::into_inner));
                self.remote.lock().unwrap_or_else(PoisonError::into_inner)
            }
        }
    }

    /// Closes the remote's connection, unless a sync is using it (that
    /// source closes it when its own next poll is far enough away).
    pub(crate) fn release(&self)
    where
        R: RadarRemote,
    {
        if self.waiting().syncs == 0 {
            self.remote.lock().unwrap_or_else(PoisonError::into_inner).release();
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
        while lane.waiting().newest == 0 {
            thread::sleep(Duration::from_millis(1));
        }
        let backfill = spawn(Priority::Backfill);
        drop(held);
        assert_eq!((rx.recv().unwrap(), rx.recv().unwrap()), (Priority::Newest, Priority::Backfill));
        newest.join().unwrap();
        backfill.join().unwrap();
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
