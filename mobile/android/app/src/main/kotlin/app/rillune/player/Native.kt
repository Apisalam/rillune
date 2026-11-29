package app.rillune.player

import android.app.Application
import android.content.Context

/** The player core. Its sound output asks for the app's context, handed over once. */
object Native {
    init {
        System.loadLibrary("rillune_mobile")
    }

    @JvmStatic
    external fun init(context: Context)
}

class Rillune : Application() {
    override fun onCreate() {
        super.onCreate()
        Native.init(applicationContext)
    }
}
