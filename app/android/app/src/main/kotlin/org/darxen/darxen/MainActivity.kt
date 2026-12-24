package org.darxen.darxen

import android.content.Intent
import android.os.Bundle
import io.flutter.embedding.android.FlutterActivity

class MainActivity : FlutterActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        // A task that a link started keeps the link: reopened from Recents
        // after Android stopped the app, it would show that radar again,
        // whatever was picked since. Start from the remembered radar instead.
        val fromRecents = intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0
        if (savedInstanceState != null || fromRecents) intent.data = null
        super.onCreate(savedInstanceState)
        // Creates the app's external files directory, owned by the app, so
        // `adb push` can put archived events there for replay
        // (`--dart-define=DARXEN_ARCHIVE=…`, tools/screenshots.py). Made by
        // `adb shell` instead, it belongs to the shell and the app can't read it.
        getExternalFilesDir(null)
    }
}
