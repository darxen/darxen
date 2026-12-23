//! Returning freed memory to the system.
//!
//! Decoding a loop frees hundreds of megabytes of multi-megabyte buffers.
//! glibc keeps them in its heaps to reuse, which makes the next decodes
//! faster but holds about 150 MB for good. So they are given back once
//! decoding has stopped for a while. The Linux runner (`main.cc`) limits glibc
//! to two heaps, as trimming leaves the free end of all but the first.

/// Gives free memory back to the system once this hasn't been called for a
/// few seconds. Does nothing where the allocator does so itself.
pub(crate) fn trim_when_idle() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    glibc::trim_when_idle();
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
mod glibc {
    use std::{
        sync::{
            mpsc::{self, Sender},
            LazyLock,
        },
        thread,
        time::Duration,
    };

    /// How long decoding has to have stopped.
    const IDLE: Duration = Duration::from_secs(3);

    unsafe extern "C" {
        /// `man 3 malloc_trim`: releases the free pages of every heap.
        fn malloc_trim(pad: usize) -> i32;
    }

    static WORK: LazyLock<Option<Sender<()>>> = LazyLock::new(|| {
        let (tx, rx) = mpsc::channel();
        let run = move || {
            while rx.recv().is_ok() {
                while rx.recv_timeout(IDLE).is_ok() {} // until a quiet spell
                let _span = darxen_perf::span("mem", "trim");
                // SAFETY: thread-safe, and touches only free memory.
                unsafe { malloc_trim(0) };
            }
        };
        thread::Builder::new().name("memory-trim".into()).spawn(run).ok().map(|_| tx)
    });

    pub(super) fn trim_when_idle() {
        if let Some(tx) = &*WORK {
            let _ = tx.send(());
        }
    }
}
