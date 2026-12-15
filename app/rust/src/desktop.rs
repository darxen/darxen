//! Desktop install and update hooks (Velopack), run by the native runner
//! before Flutter starts.

/// Runs Velopack's startup hook, first thing in the runner's `main()`.
///
/// When the installer, updater or uninstaller starts Darxen with a hook
/// argument (such as `--veloapp-install`), this handles it and exits the
/// process without a window. Otherwise it returns, and also when Darxen
/// wasn't installed by Velopack (`flutter run`, a plain bundle): then
/// there is nothing to do, and updates stay off.
#[no_mangle]
pub extern "C" fn darxen_desktop_startup() {
    // Never unwind into C, and never stop Darxen from starting.
    let _ = std::panic::catch_unwind(|| {
        velopack::VelopackApp::build().run();
    });
}
