package app.rillune.player

import android.app.Application
import android.content.Context
import android.system.Os
import com.ryanheise.audioservice.Direct
import java.io.File

/** The player core. Its sound output asks for the app's context, handed over once. */
object Native {
    init {
        System.loadLibrary("rillune_mobile")
    }

    /** FFmpeg lies beside the player core, from where alone a program of an app may be started. */
    fun tools(context: Context) {
        val ffmpeg = File(context.applicationInfo.nativeLibraryDir, "libffmpeg.so")
        if (ffmpeg.canExecute()) Os.setenv("RILLUNE_FFMPEG", ffmpeg.path, true)
    }

    @JvmStatic
    external fun init(context: Context)

    /** What the lock screen, a headset or a car asks for. False while the player has not started. */
    @JvmStatic
    external fun control(what: String, position: Long): Boolean
}

class Rillune : Application() {
    override fun onCreate() {
        super.onCreate()
        Native.tools(applicationContext)
        Native.init(applicationContext)
        Direct.to = Direct.To { what, position -> Native.control(what, position) }
    }
}
