package app.rillune.player

import android.content.ContentProvider
import android.content.ContentValues
import android.database.Cursor
import android.net.Uri
import android.os.ParcelFileDescriptor
import android.os.StrictMode
import java.io.File
import java.io.FileNotFoundException
import java.net.HttpURLConnection
import java.net.URL

/**
 * The covers of the lists a car shows. It is open only to the few apps that show them, and
 * hands out nothing but covers: from the app's own folder, or from the services' picture hosts.
 */
class Art : ContentProvider() {
    private val known = setOf(
        "app.rillune.player", "com.google.android.projection.gearhead", "com.google.android.googlequicksearchbox",
        "com.google.android.carassistant", "com.google.android.apps.automotive.templates.host", "com.android.systemui",
        "com.android.bluetooth", "com.google.android.bluetooth", "com.google.android.wearable.app",
    )
    private val hosts = listOf("ytimg.com", "ggpht.com", "googleusercontent.com", "sndcdn.com", "archive.org")

    override fun onCreate() = true
    override fun getType(uri: Uri) = "image/jpeg"

    override fun openFile(uri: Uri, mode: String): ParcelFileDescriptor {
        if (mode != "r" || callingPackage !in known) throw FileNotFoundException()
        val of = uri.getQueryParameter("of") ?: throw FileNotFoundException()
        val file = if (of.startsWith("/")) own(of) else fetched(of)
        return ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY)
    }

    private fun own(path: String): File {
        val folder = File(context!!.filesDir, "rillune").canonicalFile
        val file = File(path).canonicalFile
        val covers = listOf("covers", "covers-square").map { File(folder, it) }
        if (covers.none { file.startsWith(it) } || !file.isFile) throw FileNotFoundException()
        return file
    }

    private fun fetched(address: String): File {
        val url = URL(address)
        if (url.protocol != "https" || hosts.none { url.host == it || url.host.endsWith(".$it") }) throw FileNotFoundException()
        val folder = File(context!!.cacheDir, "car").apply { mkdirs() }
        val file = File(folder, Integer.toHexString(address.hashCode()) + "_" + address.length)
        if (file.isFile) return file
        // Whoever asks from its drawing thread brings that thread's rules along; this one may wait.
        val rules = StrictMode.allowThreadDiskWrites()
        StrictMode.setThreadPolicy(StrictMode.ThreadPolicy.LAX)
        val http = url.openConnection() as HttpURLConnection
        http.connectTimeout = 6000
        http.readTimeout = 6000
        http.instanceFollowRedirects = false
        try {
            if (http.responseCode != 200 || http.contentLength > 4_000_000) throw FileNotFoundException()
            val bytes = http.inputStream.use { it.readNBytesOrAll(4_000_000) }
            folder.listFiles()?.sortedBy { it.lastModified() }?.dropLast(59)?.forEach { it.delete() }
            val part = File.createTempFile("part", null, folder)
            part.writeBytes(bytes)
            part.renameTo(file)
        } catch (e: FileNotFoundException) {
            throw e
        } catch (e: Exception) {
            throw FileNotFoundException(e.message)
        } finally {
            http.disconnect()
            StrictMode.setThreadPolicy(rules)
        }
        return file
    }

    private fun java.io.InputStream.readNBytesOrAll(most: Int): ByteArray {
        val out = java.io.ByteArrayOutputStream()
        val buffer = ByteArray(16384)
        while (out.size() <= most) {
            val n = read(buffer)
            if (n < 0) return out.toByteArray()
            out.write(buffer, 0, n)
        }
        throw FileNotFoundException()
    }

    override fun query(uri: Uri, what: Array<String>?, where: String?, with: Array<String>?, order: String?): Cursor? = null
    override fun insert(uri: Uri, values: ContentValues?): Uri? = null
    override fun delete(uri: Uri, where: String?, with: Array<String>?) = 0
    override fun update(uri: Uri, values: ContentValues?, where: String?, with: Array<String>?) = 0
}
