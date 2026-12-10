package org.darxen.darxen.car

import android.app.Presentation
import android.content.Intent
import android.graphics.Rect
import android.hardware.display.DisplayManager
import android.hardware.display.VirtualDisplay
import android.util.Log
import androidx.car.app.AppManager
import androidx.car.app.CarAppService
import androidx.car.app.CarContext
import androidx.car.app.Screen
import androidx.car.app.Session
import androidx.car.app.SurfaceCallback
import androidx.car.app.SurfaceContainer
import androidx.car.app.model.Action
import androidx.car.app.model.ActionStrip
import androidx.car.app.model.CarIcon
import androidx.car.app.model.ItemList
import androidx.car.app.model.ListTemplate
import androidx.car.app.model.Row
import androidx.car.app.model.Template
import androidx.car.app.navigation.model.MapController
import androidx.car.app.navigation.model.MapWithContentTemplate
import androidx.car.app.validation.HostValidator
import androidx.core.graphics.drawable.IconCompat
import androidx.lifecycle.DefaultLifecycleObserver
import androidx.lifecycle.LifecycleOwner
import io.flutter.FlutterInjector
import io.flutter.embedding.android.FlutterView
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.embedding.engine.dart.DartExecutor
import io.flutter.plugin.common.MethodChannel
import org.darxen.darxen.R

/**
 * Darxen on Android Auto, in the weather category: the phone app's radar
 * map, drawn by a second Flutter engine (the `carMain` Dart entry point,
 * `lib/src/car_app.dart`) straight onto the car's surface, under the host's
 * own driver-safe controls.
 */
class DarxenCarAppService : CarAppService() {
    // Any host: Android Auto, and the Desktop Head Unit for sideloaded builds.
    override fun createHostValidator(): HostValidator = HostValidator.ALLOW_ALL_HOSTS_VALIDATOR

    override fun onCreateSession(): Session = DarxenCarSession()
}

/**
 * One connection to a car: its own Flutter engine and screen, destroyed with
 * it. The process can outlive the connection (Android keeps it between
 * drives), so everything the screen holds is released here even when the
 * host never reports its surface destroyed.
 */
class DarxenCarSession : Session() {
    private var engine: FlutterEngine? = null
    private var screen: DarxenCarScreen? = null

    override fun onCreateScreen(intent: Intent): Screen {
        val engine = FlutterEngine(carContext).also { engine = it }
        val loader = FlutterInjector.instance().flutterLoader()
        engine.dartExecutor.executeDartEntrypoint(
            DartExecutor.DartEntrypoint(loader.findAppBundlePath(), "carMain"),
        )
        lifecycle.addObserver(
            object : DefaultLifecycleObserver {
                override fun onDestroy(owner: LifecycleOwner) {
                    // The display first: its view is attached to the engine.
                    this@DarxenCarSession.screen?.release()
                    this@DarxenCarSession.screen = null
                    this@DarxenCarSession.engine?.destroy()
                    this@DarxenCarSession.engine = null
                }
            },
        )
        return DarxenCarScreen(carContext, engine).also { screen = it }
    }
}

/**
 * The map: the Flutter engine renders to the host's surface, the host's
 * touch and rotary input and its buttons go to Dart over
 * `org.darxen.darxen/car`, and Dart's `state` relabels the buttons.
 */
class DarxenCarScreen(carContext: CarContext, private val engine: FlutterEngine) :
    Screen(carContext), SurfaceCallback {

    private val channel = MethodChannel(engine.dartExecutor.binaryMessenger, CHANNEL)

    /** What Dart last reported: `{site, product, playing, message, summary, detail}`. */
    private var state: Map<*, *> = emptyMap<String, Any?>()

    init {
        channel.setMethodCallHandler { call, result ->
            if (call.method == "state") {
                state = call.arguments as? Map<*, *> ?: emptyMap<String, Any?>()
                invalidate()
                result.success(null)
            } else {
                result.notImplemented()
            }
        }
        carContext.getCarService(AppManager::class.java).setSurfaceCallback(this)
        // A screen popped or its session ended: let go of the display even if
        // the host never said the surface was destroyed.
        lifecycle.addObserver(
            object : DefaultLifecycleObserver {
                override fun onDestroy(owner: LifecycleOwner) {
                    release()
                }
            },
        )
    }

    private fun send(method: String, args: Map<String, Any> = emptyMap()) {
        // Drags arrive many times a second: left out.
        if (method != "onScroll") Log.d(TAG, "$method $args")
        channel.invokeMethod(method, args)
    }

    // -- The surface ------------------------------------------------------------

    /**
     * The host's surface, as a private display: a [Presentation] on it holds
     * an ordinary [FlutterView] attached to the car engine. (Rendering the
     * engine straight to the host's surface fails: its EGL/Vulkan window
     * surface can't be created on it.)
     */
    private var display: VirtualDisplay? = null
    private var presentation: Presentation? = null
    private var view: FlutterView? = null

    override fun onSurfaceAvailable(container: SurfaceContainer) {
        val surface = container.surface
        Log.i(TAG, "surface available: ${container.width}x${container.height} @${container.dpi}dpi")
        if (surface == null || container.width <= 0 || container.height <= 0) return
        release()
        val displays = carContext.getSystemService(DisplayManager::class.java)
        val display = displays.createVirtualDisplay(
            "Darxen car",
            container.width,
            container.height,
            container.dpi,
            surface,
            DisplayManager.VIRTUAL_DISPLAY_FLAG_OWN_CONTENT_ONLY,
        ).also { display = it }
        liveDisplays++
        Log.i(TAG, "display created ($liveDisplays alive)")
        val presentation = Presentation(carContext, display.display).also { presentation = it }
        val view = FlutterView(presentation.context).also { view = it }
        presentation.setContentView(view)
        view.attachToFlutterEngine(engine)
        presentation.show()
        engine.lifecycleChannel.appIsResumed()
    }

    override fun onSurfaceDestroyed(container: SurfaceContainer) {
        Log.i(TAG, "surface destroyed")
        engine.lifecycleChannel.appIsPaused()
        release()
    }

    /**
     * Lets go of the display, its presentation and view. Safe to call more
     * than once; each step runs even if an earlier one throws (a presentation
     * whose display has gone), so the [VirtualDisplay] is always released.
     */
    fun release() {
        val view = view.also { view = null }
        val presentation = presentation.also { presentation = null }
        val display = display.also { display = null }
        if (display == null && view == null && presentation == null) return
        try {
            view?.detachFromFlutterEngine()
        } catch (e: RuntimeException) {
            Log.w(TAG, "detaching the car view", e)
        }
        try {
            presentation?.dismiss()
        } catch (e: RuntimeException) {
            Log.w(TAG, "dismissing the car presentation", e)
        }
        display?.release()
        if (display != null) liveDisplays--
        Log.i(TAG, "display released ($liveDisplays alive)")
    }

    override fun onVisibleAreaChanged(visibleArea: Rect) {
        Log.i(TAG, "visible area $visibleArea")
        send(
            "onVisibleAreaChanged",
            mapOf(
                "left" to visibleArea.left,
                "top" to visibleArea.top,
                "right" to visibleArea.right,
                "bottom" to visibleArea.bottom,
            ),
        )
    }

    // -- Touch and rotary input -------------------------------------------------

    override fun onScroll(distanceX: Float, distanceY: Float) {
        send("onScroll", mapOf("dx" to distanceX.toDouble(), "dy" to distanceY.toDouble()))
    }

    override fun onScale(focusX: Float, focusY: Float, scaleFactor: Float) {
        send(
            "onScale",
            mapOf(
                "focusX" to focusX.toDouble(),
                "focusY" to focusY.toDouble(),
                "scaleFactor" to scaleFactor.toDouble(),
            ),
        )
    }

    override fun onClick(x: Float, y: Float) {
        send("onClick", mapOf("x" to x.toDouble(), "y" to y.toDouble()))
    }

    // -- The template -----------------------------------------------------------

    override fun onGetTemplate(): Template {
        val product = state["product"] as? String ?: "Radar"
        val playing = state["playing"] as? Boolean ?: false
        val actions = ActionStrip.Builder()
            .addAction(button(product) { send("cycleProduct") })
            .addAction(button(if (playing) "Live" else "Loop") { send("toggleLoop") })
            .build()
        val mapActions = ActionStrip.Builder()
            .addAction(iconButton(R.drawable.ic_car_my_location) { send("followLocation") })
            .addAction(iconButton(R.drawable.ic_car_zoom_in) { send("zoomBy", mapOf("factor" to ZOOM_STEP)) })
            .addAction(iconButton(R.drawable.ic_car_zoom_out) { send("zoomBy", mapOf("factor" to 1 / ZOOM_STEP)) })
            .addAction(Action.PAN)
            .build()
        return MapWithContentTemplate.Builder()
            .setContentTemplate(card())
            .setMapController(MapController.Builder().setMapActionStrip(mapActions).build())
            .setActionStrip(actions)
            .build()
    }

    /**
     * The card in the top-left corner, kept small: one row, no header. The
     * radar and tilt as its title, the newest scan's time and maximum under
     * it. With no radar to show, only a short title: the map's own text says
     * why at full length (the card would cut it off).
     */
    private fun card(): Template {
        val message = state["message"] as? String
        val summary = state["summary"] as? String
        val detail = state["detail"] as? String
        val row = Row.Builder().setTitle(
            when {
                message != null -> "No radar chosen"
                summary != null -> summary
                else -> "Finding a radar…"
            },
        )
        if (message == null && detail != null) row.addText(detail)
        return ListTemplate.Builder()
            .setSingleList(ItemList.Builder().addItem(row.build()).build())
            .build()
    }

    private fun button(title: String, onClick: () -> Unit): Action =
        Action.Builder().setTitle(title).setOnClickListener(onClick).build()

    private fun iconButton(icon: Int, onClick: () -> Unit): Action =
        Action.Builder()
            .setIcon(CarIcon.Builder(IconCompat.createWithResource(carContext, icon)).build())
            .setOnClickListener(onClick)
            .build()

    companion object {
        const val CHANNEL = "org.darxen.darxen/car"
        private const val TAG = "DarxenCar"

        /**
         * "Darxen car" displays created and not yet released, in this process:
         * logged on each change, so a leak shows in `adb logcat -s DarxenCar`.
         */
        private var liveDisplays = 0

        /** The `+` button's zoom factor (`carZoomStep` in Dart). */
        const val ZOOM_STEP = 1.4
    }
}
