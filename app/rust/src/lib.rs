pub mod api;
mod cut_memo;
#[cfg(any(target_os = "linux", target_os = "windows"))]
mod desktop;
mod frb_generated;
mod memory;
mod projection;
mod updater;
