package org.darxen.darxen.car

import android.content.Intent
import android.graphics.Rect
import android.view.ViewConfiguration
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
import androidx.car.app.model.MessageTemplate
import androidx.car.app.model.Template
import androidx.car.app.navigation.model.MapController
import androidx.car.app.navigation.model.MapWithContentTemplate
import androidx.car.app.validation.HostValidator
import androidx.core.graphics.drawable.IconCompat
import androidx.lifecycle.DefaultLifecycleObserver
import androidx.lifecycle.LifecycleOwner
import io.flutter.FlutterInjector
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.embedding.engine.dart.DartExecutor
import io.flutter.embedding.engine.renderer.FlutterRenderer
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

/** One connection to a car: its own Flutter engine, destroyed with it. */
class DarxenCarSession : Session() {
    private var engine: FlutterEngine? = null

    override fun onCreateScreen(intent: Intent): Screen {
        val engine = FlutterEngine(carContext).also { engine = it }
        val loader = FlutterInjector.instance().flutterLoader()
        engine.dartExecutor.executeDartEntrypoint(
            DartExecutor.DartEntrypoint(loader.findAppBundlePath(), "carMain"),
        )
        lifecycle.addObserver(
            object : DefaultLifecycleObserver {
                override fun onDestroy(owner: LifecycleOwner) {
                    this@DarxenCarSession.engine?.destroy()
                    this@DarxenCarSession.engine = null
                }
            },
        )
        return DarxenCarScreen(carContext, engine)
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

    /** What Dart last reported: `{site, product, playing, message}`. */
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
    }

    private fun send(method: String, args: Map<String, Any> = emptyMap()) {
        channel.invokeMethod(method, args)
    }

    // -- The surface ------------------------------------------------------------

    override fun onSurfaceAvailable(container: SurfaceContainer) {
        val surface = container.surface ?: return
        if (container.width <= 0 || container.height <= 0) return
        val renderer = engine.renderer
        renderer.startRenderingToSurface(surface, false)
        renderer.surfaceChanged(container.width, container.height)
        renderer.setViewportMetrics(
            FlutterRenderer.ViewportMetrics().apply {
                width = container.width
                height = container.height
                devicePixelRatio = container.dpi / 160f
                physicalTouchSlop = ViewConfiguration.get(carContext).scaledTouchSlop
            },
        )
        engine.lifecycleChannel.appIsResumed()
    }

    override fun onSurfaceDestroyed(container: SurfaceContainer) {
        engine.lifecycleChannel.appIsPaused()
        engine.renderer.stopRenderingToSurface()
    }

    override fun onVisibleAreaChanged(visibleArea: Rect) {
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
        val site = state["site"] as? String
        val message = state["message"] as? String
            ?: if (site == null) "Finding a radar…" else "$site · $product"
        return MapWithContentTemplate.Builder()
            .setContentTemplate(
                MessageTemplate.Builder(message)
                    .setTitle("Darxen")
                    .build(),
            )
            .setMapController(MapController.Builder().setMapActionStrip(mapActions).build())
            .setActionStrip(actions)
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

        /** The `+` button's zoom factor (`carZoomStep` in Dart). */
        const val ZOOM_STEP = 1.4
    }
}
