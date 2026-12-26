package app.rillune.player

import android.Manifest
import android.app.Activity
import android.content.ClipData
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.media.AudioDeviceInfo
import android.media.AudioManager
import android.media.MediaRouter2
import android.media.MediaScannerConnection
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.net.Uri
import android.net.wifi.WifiManager
import android.os.Build
import android.os.Environment
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import android.speech.tts.TextToSpeech
import android.view.WindowManager
import androidx.core.content.FileProvider
import com.ryanheise.audioservice.AudioServicePlugin
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.plugin.common.MethodChannel
import java.io.File
import java.lang.ref.WeakReference

/** What Android does for the app: asked for by the Dart side, with a page on the screen or without one. */
object Phone {
    private var channel: MethodChannel? = null
    private var engine: WeakReference<FlutterEngine>? = null
    private var screen: WeakReference<Activity>? = null
    private var asked: MethodChannel.Result? = null
    private var lock: WifiManager.MulticastLock? = null
    private var voice: TextToSpeech? = null
    private var listening = false
    private var last = ""
    private val waiting = mutableListOf<Pair<String, Any>>()
    private var first = ""

    /** The Dart side has asked for what it was opened with, so it listens now. */
    var started = false
        private set
    private val main = Handler(Looper.getMainLooper())

    fun attach(to: FlutterEngine, context: Context) {
        if (engine?.get() === to) return
        engine = WeakReference(to)
        started = false
        val app = context.applicationContext
        channel = MethodChannel(to.dartExecutor.binaryMessenger, "rillune").apply {
            setMethodCallHandler { call, result ->
                try {
                    answer(app, call.method, call.arguments, result)
                } catch (e: Exception) {
                    result.error("rillune", e.message, null)
                }
            }
        }
        // Dart may have begun before there was anybody to ask.
        main.post { channel?.invokeMethod("hello", null) }
        if (!listening) {
            listening = true
            app.getSystemService(ConnectivityManager::class.java)
                .registerDefaultNetworkCallback(object : ConnectivityManager.NetworkCallback() {
                    override fun onCapabilitiesChanged(network: Network, can: NetworkCapabilities) = net(if (free(can)) "wifi" else "other")
                    override fun onLost(network: Network) = net("none")
                })
        }
    }

    /** The engine, started when nothing has started it yet: a widget was pressed. */
    fun wake(context: Context) = attach(AudioServicePlugin.getFlutterEngine(context.applicationContext), context)

    fun show(activity: Activity) {
        screen = WeakReference(activity)
    }

    /** What the app was opened for; the app asks for the first one itself. */
    fun opened(what: String, running: Boolean) {
        if (what.isEmpty()) return
        if (running) tell("open", what) else first = what
    }

    fun tell(what: String, value: Any) {
        main.post {
            // Nobody listens yet when a widget has only just started the app.
            if (started) channel?.invokeMethod(what, value) else if (what != "network") waiting += what to value
        }
    }

    fun granted(yes: Boolean) {
        asked?.success(yes)
        asked = null
    }

    /** Told only when it has changed: Android reports every change of the signal. */
    private fun net(now: String) {
        if (now == last) return
        last = now
        tell("network", now)
    }

    private fun free(can: NetworkCapabilities?) = can != null &&
        (can.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) || can.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET))

    private fun allowed(app: Context, what: String) = app.checkSelfPermission(what) == PackageManager.PERMISSION_GRANTED

    private fun ask(app: Context, result: MethodChannel.Result, vararg need: String) {
        val on = screen?.get()
        if (need.all { allowed(app, it) }) return result.success(true)
        if (on == null) return result.success(false)
        asked?.success(false)
        asked = result
        on.requestPermissions(need, 7)
    }

    private fun start(app: Context, intent: Intent): Boolean = try {
        val on = screen?.get()
        if (on == null) intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        (on ?: app).startActivity(intent)
        true
    } catch (e: Exception) {
        false
    }

    private fun answer(app: Context, what: String, with: Any?, result: MethodChannel.Result) {
        when (what) {
            "version" -> result.success(app.packageManager.getPackageInfo(app.packageName, 0).versionName)
            "start" -> {
                val net = app.getSystemService(ConnectivityManager::class.java)
                @Suppress("DEPRECATION")
                val music = Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_MUSIC)
                result.success(mapOf("wifi" to free(net.getNetworkCapabilities(net.activeNetwork)), "folder" to "$music/Rillune", "open" to first))
                first = ""
                started = true
                main.post {
                    waiting.forEach { (what, value) -> channel?.invokeMethod(what, value) }
                    waiting.clear()
                }
            }
            "open" -> result.success(start(app, Intent(Intent.ACTION_VIEW, Uri.parse(with as String))))
            "share" -> result.success(start(app, Intent.createChooser(
                Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, with as String), null)))
            "share_file" -> {
                val uri = FileProvider.getUriForFile(app, "${app.packageName}.files", File(with as String))
                val send = Intent(Intent.ACTION_SEND).setType(if (with.endsWith(".png")) "image/png" else "audio/*")
                    .putExtra(Intent.EXTRA_STREAM, uri)
                    .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                send.clipData = ClipData.newRawUri(null, uri)
                result.success(start(app, Intent.createChooser(send, null)))
            }
            "install" -> {
                val uri = FileProvider.getUriForFile(app, "${app.packageName}.files", File(with as String))
                result.success(start(app, Intent(Intent.ACTION_VIEW)
                    .setDataAndType(uri, "application/vnd.android.package-archive")
                    .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)))
            }
            "scan" -> {
                val files = (with as List<*>).map { it.toString() }.toTypedArray()
                MediaScannerConnection.scanFile(app, files, null, null)
                result.success(true)
            }
            "music" -> ask(app, result, if (Build.VERSION.SDK_INT >= 33) Manifest.permission.READ_MEDIA_AUDIO else Manifest.permission.READ_EXTERNAL_STORAGE)
            // Music/Rillune needs no leave from Android 11 on. The notification does, from 13 on.
            "store" -> when {
                Build.VERSION.SDK_INT < 30 -> ask(app, result, Manifest.permission.WRITE_EXTERNAL_STORAGE, Manifest.permission.READ_EXTERNAL_STORAGE)
                Build.VERSION.SDK_INT >= 33 -> {
                    val kept = app.getSharedPreferences("outside", 0)
                    if (kept.getBoolean("asked", false)) return result.success(true)
                    kept.edit().putBoolean("asked", true).apply()
                    ask(app, result, Manifest.permission.POST_NOTIFICATIONS)
                }
                else -> result.success(true)
            }
            "awake" -> {
                screen?.get()?.window?.run {
                    if (with == true) addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
                    else clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
                }
                result.success(true)
            }
            // The DJ's words, in the phone's own voice.
            "speak" -> {
                val words = with as? String ?: ""
                val ready = voice
                if (ready != null) {
                    ready.speak(words, TextToSpeech.QUEUE_FLUSH, null, "dj")
                } else {
                    var made: TextToSpeech? = null
                    made = TextToSpeech(app) { status ->
                        if (status == TextToSpeech.SUCCESS) made?.speak(words, TextToSpeech.QUEUE_FLUSH, null, "dj")
                    }
                    voice = made
                }
                result.success(true)
            }
            "multicast" -> {
                if (with == true && lock == null) {
                    lock = app.getSystemService(WifiManager::class.java).createMulticastLock("rillune").apply {
                        setReferenceCounted(false)
                        acquire()
                    }
                } else if (with != true) {
                    lock?.release()
                    lock = null
                }
                result.success(true)
            }
            "output" -> result.success(output(app))
            "volume" -> {
                val sound = app.getSystemService(AudioManager::class.java)
                val top = sound.getStreamMaxVolume(AudioManager.STREAM_MUSIC)
                sound.setStreamVolume(AudioManager.STREAM_MUSIC, Math.round((with as Number).toFloat() * top), 0)
                result.success(true)
            }
            "outputs" -> result.success(outputs(app))
            "outside" -> {
                Outside.take(app, with as String)
                result.success(true)
            }
            "mix" -> {
                Outside.mix(app, with as String)
                result.success(true)
            }
            else -> result.notImplemented()
        }
    }

    private fun output(app: Context): Map<String, Any> {
        val sound = app.getSystemService(AudioManager::class.java)
        val found = sound.getDevices(AudioManager.GET_DEVICES_OUTPUTS)
        val volume = sound.getStreamVolume(AudioManager.STREAM_MUSIC).toDouble() / sound.getStreamMaxVolume(AudioManager.STREAM_MUSIC)
        val air = found.firstOrNull { it.type == AudioDeviceInfo.TYPE_BLUETOOTH_A2DP || it.type == 26 || it.type == 27 }
        val wire = found.firstOrNull {
            it.type == AudioDeviceInfo.TYPE_WIRED_HEADPHONES || it.type == AudioDeviceInfo.TYPE_WIRED_HEADSET ||
                it.type == AudioDeviceInfo.TYPE_USB_HEADSET || it.type == AudioDeviceInfo.TYPE_USB_DEVICE
        }
        return when {
            air != null -> mapOf("name" to air.productName.toString(), "note" to "Bluetooth", "icon" to "headphones", "volume" to volume)
            wire != null -> mapOf("name" to "Headphones", "note" to "By cable", "icon" to "headphones", "volume" to volume)
            else -> mapOf("name" to "This phone", "note" to "Its own speaker", "icon" to "phone", "volume" to volume)
        }
    }

    /** Android's own list of outputs, which every version hides somewhere else. */
    private fun outputs(app: Context): Boolean {
        if (Build.VERSION.SDK_INT >= 34 && MediaRouter2.getInstance(app).showSystemOutputSwitcher()) return true
        if (Build.VERSION.SDK_INT in 31..33) {
            app.sendBroadcast(Intent("com.android.systemui.action.LAUNCH_MEDIA_OUTPUT_DIALOG")
                .setPackage("com.android.systemui").putExtra("package_name", app.packageName))
            return true
        }
        if (Build.VERSION.SDK_INT >= 29 && start(app, Intent("com.android.settings.panel.action.MEDIA_OUTPUT")
                .putExtra("com.android.settings.panel.extra.PACKAGE_NAME", app.packageName))) return true
        return start(app, Intent(Settings.ACTION_BLUETOOTH_SETTINGS))
    }
}
