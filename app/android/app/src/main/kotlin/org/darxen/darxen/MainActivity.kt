package org.darxen.darxen

import android.os.Bundle
import io.flutter.embedding.android.FlutterActivity

class MainActivity : FlutterActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // Creates the app's external files directory, owned by the app, so
        // `adb push` can put archived events there for replay
        // (`--dart-define=DARXEN_ARCHIVE=…`, tools/screenshots.py). Made by
        // `adb shell` instead, it belongs to the shell and the app can't read it.
        getExternalFilesDir(null)
    }
}
