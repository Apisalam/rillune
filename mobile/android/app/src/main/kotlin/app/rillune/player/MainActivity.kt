package app.rillune.player

import android.app.SearchManager
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Bundle
import android.provider.MediaStore
import android.view.View
import com.ryanheise.audioservice.AudioServiceActivity
import io.flutter.embedding.engine.FlutterEngine

class MainActivity : AudioServiceActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        Phone.show(this)
        if (savedInstanceState == null) Phone.opened(wanted(intent), Phone.started)
        super.onCreate(savedInstanceState)
    }

    /** With a keyboard Android would draw its own frame round the whole app; the app shows its focus itself. */
    override fun onPostCreate(savedInstanceState: Bundle?) {
        super.onPostCreate(savedInstanceState)
        findViewById<View>(FLUTTER_VIEW_ID)?.defaultFocusHighlightEnabled = false
    }

    override fun configureFlutterEngine(flutterEngine: FlutterEngine) {
        super.configureFlutterEngine(flutterEngine)
        Phone.show(this)
        Phone.attach(flutterEngine, this)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        Phone.opened(wanted(intent), true)
    }

    override fun onRequestPermissionsResult(code: Int, names: Array<out String>, grants: IntArray) {
        super.onRequestPermissionsResult(code, names, grants)
        if (code == 7) Phone.granted(grants.isNotEmpty() && grants.all { it == PackageManager.PERMISSION_GRANTED })
    }

    /** A page that was asked for, or the link in a text that another app shared. */
    private fun wanted(intent: Intent?): String {
        if (intent == null || intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0) return ""
        if (intent.action == Intent.ACTION_SEND) {
            val text = intent.getStringExtra(Intent.EXTRA_TEXT) ?: return ""
            return Regex("https://\\S+").find(text)?.value ?: ""
        }
        if (intent.action == Intent.ACTION_VIEW && intent.data?.scheme == "rillune" && intent.data?.host == "tidal") return intent.data.toString()
        if (intent.action == MediaStore.INTENT_ACTION_MEDIA_PLAY_FROM_SEARCH) return "say " + (intent.getStringExtra(SearchManager.QUERY) ?: "")
        val what = intent.getStringExtra("open") ?: return ""
        return if (what.startsWith("http") || what.startsWith("say ")) "" else what
    }
}
