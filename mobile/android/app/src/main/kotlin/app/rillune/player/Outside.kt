package app.rillune.player

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.BroadcastReceiver
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.BitmapShader
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.LinearGradient
import android.graphics.Matrix
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RectF
import android.graphics.Shader
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.service.quicksettings.Tile
import android.service.quicksettings.TileService
import android.view.View
import android.widget.RemoteViews
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
import java.util.concurrent.Executors
import kotlin.math.max
import kotlin.math.min

/** What is seen of Rillune outside the app: widgets, tiles, and what is downloading. */
object Outside {
    private var now = JSONObject()
    private var mixed = JSONObject()
    private val work = Executors.newSingleThreadExecutor()
    private val main = Handler(Looper.getMainLooper())
    private val pictures = LinkedHashMap<String, Bitmap>()
    private var asleep = 0L

    private fun kept(c: Context) = c.getSharedPreferences("outside", 0)

    private fun read(c: Context) {
        if (now.length() == 0) now = parse(kept(c).getString("now", null))
        if (mixed.length() == 0) mixed = parse(kept(c).getString("mix", null))
    }

    private fun parse(text: String?) = try { JSONObject(text ?: "{}") } catch (e: Exception) { JSONObject() }

    fun take(c: Context, text: String) {
        now = parse(text)
        // After a restart the widgets show the last song, standing still.
        val calm = JSONObject(text).put("playing", false).put("down", 0).put("sleep", 0).toString()
        kept(c).edit().putString("now", calm).apply()
        draw(c)
        sleep(c)
        Saving.follow(c, now.optInt("down"), now.optDouble("done", 0.0))
    }

    fun mix(c: Context, text: String) {
        mixed = parse(text)
        kept(c).edit().putString("mix", text).apply()
        draw(c, listOf(MixWidget::class.java))
    }

    private val all = listOf(PlayerWidget::class.java, RingWidget::class.java, MixWidget::class.java, BarWidget::class.java, WordsWidget::class.java)

    fun draw(c: Context, which: List<Class<out AppWidgetProvider>> = all) {
        val manager = AppWidgetManager.getInstance(c)
        val seen = which.filter { manager.getAppWidgetIds(ComponentName(c, it)).isNotEmpty() }
        if (seen.isEmpty()) return
        read(c)
        val wanted = mutableListOf(now.optString("art"))
        if (MixWidget::class.java in seen) mixed.optJSONArray("art")?.let { a -> (0 until min(3, a.length())).forEach { wanted += a.optString(it) } }
        work.execute {
            wanted.forEach { picture(c, it) }
            for (w in seen) {
                try {
                    manager.updateAppWidget(ComponentName(c, w), views(c, w))
                } catch (_: Exception) {
                    // A launcher that has too little room for the picture keeps the one it has.
                }
            }
        }
    }

    private fun picture(c: Context, from: String): Bitmap? {
        if (from.isEmpty()) return null
        pictures[from]?.let { return it }
        val file = if (from.startsWith("/")) File(from) else File(c.cacheDir, "outside_${from.hashCode()}")
        if (!file.isFile && from.startsWith("https://")) {
            try {
                val http = URL(from).openConnection() as HttpURLConnection
                http.connectTimeout = 8000
                http.readTimeout = 8000
                val bytes = http.inputStream.use { it.readBytes() }
                c.cacheDir.listFiles { f -> f.name.startsWith("outside_") }?.sortedBy { it.lastModified() }?.dropLast(11)?.forEach { it.delete() }
                file.writeBytes(bytes)
            } catch (e: Exception) {
                return null
            }
        }
        val size = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeFile(file.path, size)
        if (size.outWidth <= 0) return null
        var less = 1
        while (min(size.outWidth, size.outHeight) / (less * 2) >= 300) less *= 2
        val got = BitmapFactory.decodeFile(file.path, BitmapFactory.Options().apply { inSampleSize = less }) ?: return null
        // A square of it, as everywhere else.
        val side = min(got.width, got.height)
        val square = Bitmap.createBitmap(got, (got.width - side) / 2, (got.height - side) / 2, side, side)
        pictures[from] = square
        while (pictures.size > 6) pictures.remove(pictures.keys.first())
        return square
    }

    private fun accent() = now.optLong("accent", 0xffa49fe0L).toInt()
    private fun onAccent() = now.optLong("on", 0xff1b1a2bL).toInt()

    private fun ask(c: Context, what: String): PendingIntent = PendingIntent.getBroadcast(
        c, what.hashCode(), Intent(c, Buttons::class.java).setAction(what), PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)

    fun page(c: Context, what: String): PendingIntent = PendingIntent.getActivity(
        c, what.hashCode(), Intent(c, MainActivity::class.java).setAction(Intent.ACTION_VIEW).putExtra("open", what).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
        PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)

    private fun views(c: Context, w: Class<*>): RemoteViews {
        val art = picture(c, now.optString("art"))
        val share = now.optDouble("share", 0.0).toFloat()
        val title = now.optString("title").ifEmpty { "Rillune" }
        val artist = now.optString("artist").ifEmpty { "Nothing is playing" }
        fun button(v: RemoteViews) {
            v.setImageViewBitmap(R.id.toggle, go(now.optBoolean("playing")))
            v.setOnClickPendingIntent(R.id.toggle, ask(c, "toggle"))
        }
        return when (w) {
            PlayerWidget::class.java -> RemoteViews(c.packageName, R.layout.w_player).apply {
                setImageViewBitmap(R.id.art, art ?: blank())
                setTextViewText(R.id.title, title)
                setTextViewText(R.id.artist, artist)
                setImageViewBitmap(R.id.tide, tide(now.optJSONArray("tide"), share))
                setOnClickPendingIntent(R.id.previous, ask(c, "previous"))
                setOnClickPendingIntent(R.id.next, ask(c, "next"))
                setOnClickPendingIntent(R.id.art, page(c, "player"))
                setOnClickPendingIntent(R.id.title, page(c, "player"))
                button(this)
            }
            RingWidget::class.java -> RemoteViews(c.packageName, R.layout.w_ring).apply {
                setImageViewBitmap(R.id.ring, ring(art, share, 360, 17f))
                setOnClickPendingIntent(R.id.ring, page(c, "player"))
                button(this)
            }
            BarWidget::class.java -> RemoteViews(c.packageName, R.layout.w_bar).apply {
                setImageViewBitmap(R.id.ring, ring(art, share, 174, 10f))
                setTextViewText(R.id.title, title)
                setTextViewText(R.id.artist, artist)
                setImageViewResource(R.id.like, if (now.optBoolean("liked")) R.drawable.ic_liked else R.drawable.ic_like)
                setInt(R.id.like, "setColorFilter", if (now.optBoolean("liked")) accent() else Color.WHITE)
                setOnClickPendingIntent(R.id.like, ask(c, "like"))
                setOnClickPendingIntent(R.id.ring, page(c, "player"))
                setOnClickPendingIntent(R.id.title, page(c, "player"))
                button(this)
            }
            MixWidget::class.java -> RemoteViews(c.packageName, R.layout.w_mix).apply {
                val a = mixed.optJSONArray("art") ?: JSONArray()
                setImageViewBitmap(R.id.mix, mixPicture((0 until min(3, a.length())).mapNotNull { picture(c, a.optString(it)) }))
                setTextViewText(R.id.title, mixed.optString("title").ifEmpty { "Today" })
                setTextColor(R.id.title, accent())
                setImageViewBitmap(R.id.toggle, go(false))
                setOnClickPendingIntent(R.id.toggle, ask(c, "play_mix"))
                setOnClickPendingIntent(R.id.mix, page(c, "mix"))
            }
            else -> RemoteViews(c.packageName, R.layout.w_words).apply {
                val line = now.optString("line")
                setTextViewText(R.id.before, now.optString("before"))
                setTextViewText(R.id.line, line.ifEmpty { title })
                setTextViewText(R.id.after, now.optString("after"))
                setViewVisibility(R.id.before, if (now.optString("before").isEmpty()) View.GONE else View.VISIBLE)
                setViewVisibility(R.id.after, if (now.optString("after").isEmpty()) View.GONE else View.VISIBLE)
                setTextViewText(R.id.artist, if (line.isEmpty()) artist else "$title, $artist")
                setOnClickPendingIntent(android.R.id.background, page(c, "words"))
            }
        }
    }

    // ------------------------------------------------------------------ drawing

    private fun paint(color: Int) = Paint(Paint.ANTI_ALIAS_FLAG or Paint.FILTER_BITMAP_FLAG).apply { this.color = color }
    private fun blank() = Bitmap.createBitmap(8, 8, Bitmap.Config.ARGB_8888).apply { eraseColor(0xff2a2938.toInt()) }

    private fun go(playing: Boolean): Bitmap {
        val b = Bitmap.createBitmap(144, 144, Bitmap.Config.ARGB_8888)
        val v = Canvas(b)
        v.drawCircle(72f, 72f, 72f, paint(accent()))
        val p = paint(onAccent())
        if (playing) {
            p.strokeWidth = 11f
            p.strokeCap = Paint.Cap.ROUND
            v.drawLine(60f, 53f, 60f, 91f, p)
            v.drawLine(84f, 53f, 84f, 91f, p)
        } else {
            p.style = Paint.Style.FILL_AND_STROKE
            p.strokeWidth = 8f
            p.strokeJoin = Paint.Join.ROUND
            v.drawPath(Path().apply { moveTo(60f, 50f); lineTo(60f, 94f); lineTo(95f, 72f); close() }, p)
        }
        return b
    }

    private fun round(v: Canvas, art: Bitmap?, x: Float, y: Float, r: Float) {
        val p = paint(0xff2a2938.toInt())
        if (art != null) {
            val s = r * 2 / art.width
            p.shader = BitmapShader(art, Shader.TileMode.CLAMP, Shader.TileMode.CLAMP).apply {
                setLocalMatrix(Matrix().apply { setScale(s, s); postTranslate(x - r, y - r) })
            }
        }
        v.drawCircle(x, y, r, p)
    }

    private fun ring(art: Bitmap?, share: Float, size: Int, wide: Float): Bitmap {
        val b = Bitmap.createBitmap(size, size, Bitmap.Config.ARGB_8888)
        val v = Canvas(b)
        val m = size / 2f
        round(v, art, m, m, m - wide * 2)
        val p = paint(0x24ffffff)
        p.style = Paint.Style.STROKE
        p.strokeWidth = wide
        v.drawCircle(m, m, m - wide / 2, p)
        p.color = accent()
        p.strokeCap = Paint.Cap.ROUND
        v.drawArc(RectF(wide / 2, wide / 2, size - wide / 2, size - wide / 2), -90f, 360f * share, false, p)
        return b
    }

    private fun tide(levels: JSONArray?, share: Float): Bitmap {
        val many = 34
        val b = Bitmap.createBitmap(480, 96, Bitmap.Config.ARGB_8888)
        val v = Canvas(b)
        val done = paint(accent())
        val left = paint(0x40ffffff)
        val step = 480f / many
        for (i in 0 until many) {
            val level = if (levels == null || levels.length() == 0) .12f
            else (levels.optInt(i * levels.length() / many) / 100f).coerceIn(.06f, 1f)
            val h = max(step * .5f, level * 92f)
            v.drawRoundRect(RectF(i * step + step * .22f, 48 - h / 2, (i + 1) * step - step * .22f, 48 + h / 2), step, step, if ((i + .5f) / many <= share) done else left)
        }
        return b
    }

    private fun mixPicture(art: List<Bitmap>): Bitmap {
        val b = Bitmap.createBitmap(360, 360, Bitmap.Config.ARGB_8888)
        val v = Canvas(b)
        v.drawColor(0xff2a2938.toInt())
        art.getOrNull(0)?.let { round(v, it, 290f, 170f, 120f) }
        art.getOrNull(1)?.let { round(v, it, 180f, 44f, 80f) }
        art.getOrNull(2)?.let { round(v, it, 60f, 150f, 52f) }
        // The name stands on it, so it goes dark below.
        val p = paint(Color.BLACK)
        p.shader = LinearGradient(0f, 120f, 0f, 360f, 0x002a2938, 0xf22a2938.toInt(), Shader.TileMode.CLAMP)
        v.drawRect(0f, 0f, 360f, 360f, p)
        return b
    }

    // ------------------------------------------------------------------ sleep

    fun channel(c: Context, id: String, name: String): String {
        c.getSystemService(NotificationManager::class.java)
            .createNotificationChannel(NotificationChannel(id, name, NotificationManager.IMPORTANCE_LOW).apply { setShowBadge(false) })
        return id
    }

    private fun sleep(c: Context) {
        val until = now.optLong("sleep")
        if (until == asleep) return
        asleep = until
        val tray = c.getSystemService(NotificationManager::class.java)
        try { TileService.requestListeningState(c, ComponentName(c, SleepTile::class.java)) } catch (_: Exception) {}
        if (until == 0L) return tray.cancel(3)
        tray.notify(3, Notification.Builder(c, channel(c, "app.rillune.player.sleep", "Sleep timer"))
            .setSmallIcon(R.drawable.ic_moon).setColor(accent()).setOngoing(true).setOnlyAlertOnce(true)
            .setContentTitle("Sleep timer").setContentText("Then the music fades out")
            .setWhen(until).setShowWhen(true).setUsesChronometer(true).setChronometerCountDown(true)
            .setContentIntent(page(c, "sleep"))
            .addAction(Notification.Action.Builder(null, "+5 minutes", ask(c, "sleep_plus")).build())
            .addAction(Notification.Action.Builder(null, "Off", ask(c, "sleep_off")).build())
            .build())
    }

    fun sleeping() = asleep > 0

    fun saving(c: Context, count: Int, done: Double): Notification =
        Notification.Builder(c, channel(c, "app.rillune.player.saving", "Downloads"))
            .setSmallIcon(R.drawable.ic_download).setColor(accent()).setOngoing(true).setOnlyAlertOnce(true)
            .setContentTitle(if (count == 1) "Downloading 1 song" else "Downloading $count songs")
            .setProgress(100, (done * 100).toInt(), done <= 0)
            .setContentIntent(page(c, "downloads"))
            .addAction(Notification.Action.Builder(null, "Pause", ask(c, "saving_pause")).build())
            .build()
}

open class RilluneWidget : AppWidgetProvider() {
    override fun onUpdate(context: Context, manager: AppWidgetManager, ids: IntArray) = Outside.draw(context, listOf(javaClass))
}

class PlayerWidget : RilluneWidget()
class RingWidget : RilluneWidget()
class MixWidget : RilluneWidget()
class BarWidget : RilluneWidget()
class WordsWidget : RilluneWidget()

/** A button outside the app was pressed. */
class Buttons : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        Phone.wake(context)
        Phone.tell("do", intent.action ?: return)
    }
}

/** Keeps the app running while songs are downloaded, with the share that is done. */
class Saving : Service() {
    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, id: Int): Int {
        val shown = Outside.saving(this, count, done)
        if (Build.VERSION.SDK_INT >= 29) startForeground(2, shown, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC) else startForeground(2, shown)
        on = this
        if (count == 0) end()
        return START_NOT_STICKY
    }

    /** Android ends it after six hours; the downloads go on as long as the app does. */
    override fun onTimeout(startId: Int, type: Int) = end()

    override fun onDestroy() {
        on = null
        super.onDestroy()
    }

    private fun end() {
        stopForeground(STOP_FOREGROUND_REMOVE)
        stopSelf()
    }

    companion object {
        private var on: Saving? = null
        private var count = 0
        private var done = 0.0

        fun follow(c: Context, many: Int, share: Double) {
            val began = many > 0 && count == 0
            count = many
            done = share
            val service = on
            when {
                many == 0 -> service?.end()
                service != null -> c.getSystemService(NotificationManager::class.java).notify(2, Outside.saving(c, many, share))
                began -> try {
                    c.startForegroundService(Intent(c, Saving::class.java))
                } catch (_: Exception) {
                    // Begun while the app was not seen: it goes on as long as Android lets it.
                }
            }
        }
    }
}

open class RilluneTile(private val what: String) : TileService() {
    override fun onClick() {
        val to = Outside.page(this, what)
        if (Build.VERSION.SDK_INT >= 34) startActivityAndCollapse(to)
        else @Suppress("DEPRECATION", "StartActivityAndCollapseDeprecated") startActivityAndCollapse(
            Intent(this, MainActivity::class.java).setAction(Intent.ACTION_VIEW).putExtra("open", what).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    }

    override fun onStartListening() {
        qsTile?.run {
            state = if (what == "sleep" && Outside.sleeping()) Tile.STATE_ACTIVE else Tile.STATE_INACTIVE
            updateTile()
        }
    }
}

class LikedTile : RilluneTile("play_liked")
class SleepTile : RilluneTile("sleep")
