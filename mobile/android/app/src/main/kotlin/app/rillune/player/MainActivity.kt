package app.rillune.player

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import androidx.core.content.FileProvider
import com.ryanheise.audioservice.AudioServiceActivity
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.plugin.common.MethodChannel
import java.io.File

class MainActivity : AudioServiceActivity() {
    private var asked: MethodChannel.Result? = null

    override fun configureFlutterEngine(flutterEngine: FlutterEngine) {
        super.configureFlutterEngine(flutterEngine)
        MethodChannel(flutterEngine.dartExecutor.binaryMessenger, "rillune").setMethodCallHandler { call, result ->
            when (call.method) {
                "open" -> result.success(start(Intent(Intent.ACTION_VIEW, Uri.parse(call.arguments as String))))
                "install" -> {
                    val file = File(call.arguments as String)
                    val uri = FileProvider.getUriForFile(this, "$packageName.files", file)
                    result.success(start(Intent(Intent.ACTION_VIEW)
                        .setDataAndType(uri, "application/vnd.android.package-archive")
                        .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)))
                }
                "music" -> {
                    val need = if (Build.VERSION.SDK_INT >= 33) Manifest.permission.READ_MEDIA_AUDIO
                    else Manifest.permission.READ_EXTERNAL_STORAGE
                    if (checkSelfPermission(need) == PackageManager.PERMISSION_GRANTED) result.success(true)
                    else {
                        asked?.success(false)
                        asked = result
                        requestPermissions(arrayOf(need), 7)
                    }
                }
                else -> result.notImplemented()
            }
        }
    }

    override fun onRequestPermissionsResult(code: Int, names: Array<out String>, grants: IntArray) {
        super.onRequestPermissionsResult(code, names, grants)
        if (code == 7) {
            asked?.success(grants.firstOrNull() == PackageManager.PERMISSION_GRANTED)
            asked = null
        }
    }

    private fun start(intent: Intent): Boolean = try {
        startActivity(intent)
        true
    } catch (e: Exception) {
        false
    }
}
