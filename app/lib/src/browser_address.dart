import 'browser_address_stub.dart'
    if (dart.library.js_interop) 'browser_address_web.dart'
    as platform;

/// Puts the app's addresses in the path (`/KTLX/N0Q`), not after a `#`.
/// Call before `runApp`; does nothing off the web.
void usePathAddresses() => platform.usePathAddresses();

/// The state saved with the browser's current history entry (a reload keeps
/// it); `null` for a new one, and off the web.
Object? initialHistoryState() => platform.initialHistoryState();

/// Moves [delta] entries through the browser's history. Does nothing past
/// its ends, and off the web.
void historyGo(int delta) => platform.historyGo(delta);
