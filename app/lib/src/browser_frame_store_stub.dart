import 'browser_frame_store.dart';

/// Not a browser: frames last as long as the app.
BrowserFrameStore platformFrameStore() => MemoryFrameStore();
