package com.mrblizo.tamurt

import android.app.PendingIntent
import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.BroadcastReceiver
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.pm.ShortcutInfo
import android.content.pm.ShortcutManager
import android.content.res.Configuration
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Typeface
import android.graphics.drawable.Icon
import android.os.Build
import android.os.Bundle
import android.text.format.DateFormat
import android.text.format.DateUtils
import android.util.Log
import android.view.View
import android.widget.RemoteViews
import org.json.JSONObject
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread

/** What comes next: today's date, the next events and today's tasks. */
class NextWidget : TamurtWidget()

/** How many emails are unread, and from whom. */
class UnreadWidget : TamurtWidget()

/** The pinned note, or the latest one, and a button for a new one. */
class NoteWidget : TamurtWidget()

/** The newest email. */
class MailWidget : TamurtWidget()

/** What there is to do, to tick off without opening Tamurt. */
class TasksWidget : TamurtWidget()

/** A circle was tapped in the tasks widget. */
class TaskTickReceiver : BroadcastReceiver() {
  override fun onReceive(context: Context, i: Intent) {
    val c = context.applicationContext
    val id = i.getIntExtra("task", 0)
    val db = Notifier.dbPath(c) ?: return
    if (id == 0) return
    val hold = goAsync()
    val worker = thread(name = "task-tick") {
      Notifier.init(c)
      Native.setKey(KeyVault.dataKey(c))
      // the tick shows at once; the task leaves the list a moment later
      Widgets.ticked = id
      Widgets.refresh(c)
      Native.taskDone(db, id)
      Thread.sleep(900)
      Widgets.ticked = 0
      Widgets.refresh(c)
      Native.syncTasks(db)
      Log.i("Tamurt", "ticked in the widget")
    }
    thread(name = "task-tick-hold") {
      worker.join(TimeUnit.SECONDS.toMillis(8))
      hold.finish()
    }
  }
}

/** The widgets on the home screen. What they show comes from Rust as one JSON text (src/widgets.rs). */
abstract class TamurtWidget : AppWidgetProvider() {
  override fun onUpdate(context: Context, manager: AppWidgetManager, ids: IntArray) = later(context)

  // made bigger or smaller: more or fewer events fit
  override fun onAppWidgetOptionsChanged(context: Context, manager: AppWidgetManager, id: Int, options: Bundle?) = later(context)

  private fun later(context: Context) {
    val c = context.applicationContext
    val hold = goAsync()
    val worker = thread(name = "widgets") { Widgets.refresh(c) }
    thread(name = "widgets-hold") {
      worker.join(TimeUnit.SECONDS.toMillis(8))
      hold.finish()
    }
  }
}

object Widgets {
  private val KINDS = mapOf("next" to NextWidget::class.java, "unread" to UnreadWidget::class.java, "note" to NoteWidget::class.java, "mail" to MailWidget::class.java, "tasks" to TasksWidget::class.java)

  private fun ids(c: Context, kind: String): IntArray =
    try {
      AppWidgetManager.getInstance(c)?.getAppWidgetIds(ComponentName(c, KINDS.getValue(kind))) ?: IntArray(0)
    } catch (_: Exception) {
      IntArray(0) // a phone without widgets
    }

  fun any(c: Context): Boolean = KINDS.keys.any { ids(c, it).isNotEmpty() }

  /** Reads what is new and draws the widgets. Not on the main thread. */
  fun refresh(c: Context) {
    if (!any(c)) return
    val db = Notifier.dbPath(c)
    val text = if (db == null) "" else {
      Notifier.init(c)
      Native.setKey(KeyVault.dataKey(c))
      Native.widgets(db)
    }
    // it could not be read just now: what the widgets show stays
    if (db == null || text.isNotEmpty()) draw(c, text)
  }

  /** The task whose circle was just tapped: it shows its tick until it leaves. */
  @Volatile var ticked = 0

  /** Only in "Tamurt Test": made-up content, so the build's own check can look at full widgets. */
  @Volatile var sample: String? = null

  fun draw(c: Context, text: String) {
    val o = try { JSONObject(sample ?: text) } catch (_: Exception) { JSONObject() }
    val m = AppWidgetManager.getInstance(c) ?: return
    for (kind in KINDS.keys) for (id in ids(c, kind)) {
      try {
        m.updateAppWidget(id, views(c, kind, o, m.getAppWidgetOptions(id)))
      } catch (e: Exception) {
        android.util.Log.w("Tamurt", "widget $kind: $e")
      }
    }
  }

  private fun views(c: Context, kind: String, o: JSONObject, size: Bundle?): RemoteViews = when (kind) {
    "next" -> next(c, o, size)
    "unread" -> unread(c, o)
    "note" -> note(c, o)
    "tasks" -> tasks(c, o, size)
    else -> mail(c, o)
  }

  // ---------------------------------------------------------------- what a tap opens

  /** Opens Tamurt; `what` is told to the interface (Notifier.receiveShare). */
  private fun go(c: Context, what: String): PendingIntent =
    PendingIntent.getActivity(c, 0, intent(c, what), PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)

  private fun intent(c: Context, what: String): Intent =
    Intent(c, MainActivity::class.java).setAction(Notifier.GO + what).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP)

  private fun open(c: Context, action: String, code: Int, fill: Intent.() -> Unit): PendingIntent =
    PendingIntent.getActivity(
      c, code,
      Intent(c, MainActivity::class.java).setAction(action).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP).apply(fill),
      PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
    )

  // ---------------------------------------------------------------- the widgets

  private fun day(form: String, ms: Long) = SimpleDateFormat(form, Locale.ENGLISH).format(Date(ms))

  private fun time(c: Context, ms: Long): String = DateFormat.getTimeFormat(c).format(Date(ms))

  private fun RemoteViews.show(id: Int, on: Boolean) = setViewVisibility(id, if (on) View.VISIBLE else View.GONE)

  private fun next(c: Context, o: JSONObject, size: Bundle?): RemoteViews {
    val port = c.resources.configuration.orientation != Configuration.ORIENTATION_LANDSCAPE
    // narrow: a smaller date, and the time under the title instead of beside it
    val wide = size?.getInt(if (port) AppWidgetManager.OPTION_APPWIDGET_MIN_WIDTH else AppWidgetManager.OPTION_APPWIDGET_MAX_WIDTH, 0) ?: 0
    val narrow = wide in 1..329
    val v = RemoteViews(c.packageName, if (narrow) R.layout.w_next_small else R.layout.w_next)
    val now = System.currentTimeMillis()
    v.setTextViewText(R.id.w_day, day("d", now))
    v.setTextViewText(R.id.w_date, day(if (narrow) "EEE, MMM" else "EEE, MMMM", now))
    val list = o.optJSONArray("events")
    val tasks = o.optInt("tasks", 0)
    v.show(R.id.w_tasks, tasks > 0)
    v.setTextViewText(R.id.w_tasks_text, if (tasks == 1) "1 task today" else "$tasks tasks today")
    // how many events fit under each other
    val high = size?.getInt(if (port) AppWidgetManager.OPTION_APPWIDGET_MAX_HEIGHT else AppWidgetManager.OPTION_APPWIDGET_MIN_HEIGHT, 0) ?: 0
    val room = (if (high > 0) high else 170) - 36 - if (tasks > 0) 30 else 0
    val fit = ((room + 12) / 52).coerceIn(1, 3)
    val rows = arrayOf(
      intArrayOf(R.id.w_e1, R.id.w_e1_time, R.id.w_e1_title, R.id.w_e1_place),
      intArrayOf(R.id.w_e2, R.id.w_e2_time, R.id.w_e2_title, R.id.w_e2_place),
      intArrayOf(R.id.w_e3, R.id.w_e3_time, R.id.w_e3_title, R.id.w_e3_place),
    )
    for ((k, r) in rows.withIndex()) {
      val e = if (k < fit) list?.optJSONObject(k) else null
      v.show(r[0], e != null)
      if (e == null) continue
      val at = e.optLong("at")
      val allDay = e.optBoolean("allDay")
      val today = DateUtils.isToday(at) || at < now
      val place = e.optString("place")
      val beside = if (!today) day("EEE", at) else if (allDay) "All day" else time(c, at)
      v.setTextViewText(r[1], beside)
      v.show(r[1], !narrow)
      v.setTextViewText(r[2], e.optString("title"))
      val under = listOf(if (narrow) beside else "", if (today || allDay) "" else time(c, at), place).filter { it.isNotEmpty() }.joinToString(", ")
      v.setTextViewText(r[3], under)
      v.show(r[3], under.isNotEmpty())
    }
    val quiet = when {
      o.optBoolean("locked") -> "Tamurt is locked. Tap to open it."
      list == null -> "Open Tamurt to see what's next."
      list.length() == 0 -> "Nothing planned for the next three days."
      else -> ""
    }
    v.show(R.id.w_quiet, quiet.isNotEmpty())
    v.setTextViewText(R.id.w_quiet, quiet)
    v.setOnClickPendingIntent(R.id.w_root, go(c, "calendar"))
    v.setOnClickPendingIntent(R.id.w_tasks, go(c, "tasks"))
    return v
  }

  private fun unread(c: Context, o: JSONObject): RemoteViews {
    val v = RemoteViews(c.packageName, R.layout.w_unread)
    val n = o.optInt("unread", 0)
    v.setTextViewText(R.id.w_count, if (n > 9999) "9999+" else n.toString())
    v.setTextViewText(R.id.w_names, if (!o.has("unread")) "Open Tamurt once" else if (n == 0) "All read" else o.optString("names"))
    v.setContentDescription(R.id.w_root, "$n unread emails")
    v.setOnClickPendingIntent(R.id.w_root, go(c, "inbox"))
    return v
  }

  private fun note(c: Context, o: JSONObject): RemoteViews {
    val v = RemoteViews(c.packageName, R.layout.w_note)
    val n = o.optJSONObject("note")
    v.setTextViewText(R.id.w_title, n?.optString("title") ?: if (o.optBoolean("locked")) "Tamurt is locked" else "Notes")
    v.setTextViewText(R.id.w_text, n?.optString("text") ?: if (o.optBoolean("locked")) "Tap to open it." else "A pinned note stands here.")
    v.setTextViewText(R.id.w_kind, if (n == null) "" else if (n.optBoolean("pinned")) "Pinned" else "Latest note")
    val sid = n?.optString("sid") ?: ""
    v.setOnClickPendingIntent(R.id.w_root, if (sid.isEmpty()) go(c, "notes") else open(c, Notifier.OPEN_NOTE, sid.hashCode()) { putExtra(Notifier.KEY, "0|page:$sid") })
    v.setOnClickPendingIntent(R.id.w_add, go(c, "note"))
    return v
  }

  private val TASKS = arrayOf(
    intArrayOf(R.id.w_t1, R.id.w_t1_box, R.id.w_t1_title, R.id.w_t1_due), intArrayOf(R.id.w_t2, R.id.w_t2_box, R.id.w_t2_title, R.id.w_t2_due),
    intArrayOf(R.id.w_t3, R.id.w_t3_box, R.id.w_t3_title, R.id.w_t3_due), intArrayOf(R.id.w_t4, R.id.w_t4_box, R.id.w_t4_title, R.id.w_t4_due),
    intArrayOf(R.id.w_t5, R.id.w_t5_box, R.id.w_t5_title, R.id.w_t5_due), intArrayOf(R.id.w_t6, R.id.w_t6_box, R.id.w_t6_title, R.id.w_t6_due),
  )

  private fun tasks(c: Context, o: JSONObject, size: Bundle?): RemoteViews {
    val v = RemoteViews(c.packageName, R.layout.w_tasks)
    val list = o.optJSONArray("todo")
    val open = o.optInt("open", 0)
    val today = o.optInt("tasks", 0)
    v.setTextViewText(R.id.w_kind, if (today > 0) "$today today" else if (open > 0) "$open open" else "")
    val port = c.resources.configuration.orientation != Configuration.ORIENTATION_LANDSCAPE
    val high = size?.getInt(if (port) AppWidgetManager.OPTION_APPWIDGET_MAX_HEIGHT else AppWidgetManager.OPTION_APPWIDGET_MIN_HEIGHT, 0) ?: 0
    val fit = (((if (high > 0) high else 240) - 62) / 44).coerceIn(1, TASKS.size)
    val now = System.currentTimeMillis()
    for ((k, r) in TASKS.withIndex()) {
      val t = if (k < fit) list?.optJSONObject(k) else null
      v.show(r[0], t != null)
      if (t == null) continue
      val id = t.optInt("id")
      val due = t.optLong("due")
      val done = id == ticked
      v.setImageViewResource(r[1], if (done) R.drawable.w_ic_done else R.drawable.w_ic_open)
      v.setContentDescription(r[1], "Done: " + t.optString("title"))
      v.setTextViewText(r[2], t.optString("title"))
      v.setInt(r[2], "setPaintFlags", Paint.ANTI_ALIAS_FLAG or if (done) Paint.STRIKE_THRU_TEXT_FLAG else 0)
      val late = due in 1 until now && !DateUtils.isToday(due)
      val day = when {
        due <= 0 -> ""
        DateUtils.isToday(due) -> "Today"
        DateUtils.isToday(due - DateUtils.DAY_IN_MILLIS) -> "Tomorrow"
        due > now && due - now < 6 * DateUtils.DAY_IN_MILLIS -> day("EEE", due)
        else -> day("d MMM", due)
      }
      v.setTextViewText(r[3], day)
      // by its name, so that it follows when the phone turns dark
      val ink = if (late) R.color.w_late else R.color.w_mute
      if (Build.VERSION.SDK_INT >= 31) v.setColor(r[3], "setTextColor", ink) else v.setTextColor(r[3], c.getColor(ink))
      v.show(r[3], day.isNotEmpty())
      v.setOnClickPendingIntent(
        r[1],
        PendingIntent.getBroadcast(c, id, Intent(c, TaskTickReceiver::class.java).putExtra("task", id), PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT),
      )
      v.setOnClickPendingIntent(r[0], go(c, "tasks"))
    }
    val quiet = when {
      o.optBoolean("locked") -> "Tamurt is locked. Tap to open it."
      list == null -> "Open Tamurt to see your tasks."
      list.length() == 0 -> "Nothing to do. Enjoy it."
      else -> ""
    }
    v.show(R.id.w_quiet, quiet.isNotEmpty())
    v.setTextViewText(R.id.w_quiet, quiet)
    v.setOnClickPendingIntent(R.id.w_root, go(c, "tasks"))
    v.setOnClickPendingIntent(R.id.w_add, go(c, "task"))
    return v
  }

  private fun mail(c: Context, o: JSONObject): RemoteViews {
    val v = RemoteViews(c.packageName, R.layout.w_mail)
    val m = o.optJSONObject("mail")
    v.setTextViewText(R.id.w_name, m?.optString("name") ?: if (o.optBoolean("locked")) "Tamurt is locked" else "No email yet")
    v.setTextViewText(R.id.w_subject, m?.optString("subject") ?: if (o.optBoolean("locked")) "Tap to open it" else "The newest one stands here")
    val at = m?.optLong("at") ?: 0L
    val days = (System.currentTimeMillis() - at) / DateUtils.DAY_IN_MILLIS
    v.setTextViewText(R.id.w_time, if (m == null) "" else if (DateUtils.isToday(at)) time(c, at) else if (days in 0..5) day("EEE", at) else day("d MMM", at))
    v.show(R.id.w_face, m != null)
    if (m != null) v.setImageViewBitmap(R.id.w_face, face(c, m.optString("initials"), m.optString("face")))
    val id = m?.optInt("id") ?: 0
    v.setOnClickPendingIntent(R.id.w_root, if (id == 0) go(c, "inbox") else open(c, Notifier.OPEN_MAIL, id) { putExtra(Notifier.MESSAGE, id) })
    return v
  }

  /** The sender's initials in a circle, as in the list of emails. */
  private fun face(c: Context, text: String, colour: String): Bitmap {
    val s = (44 * c.resources.displayMetrics.density).toInt().coerceIn(44, 176)
    val b = Bitmap.createBitmap(s, s, Bitmap.Config.ARGB_8888)
    val canvas = Canvas(b)
    val p = Paint(Paint.ANTI_ALIAS_FLAG)
    p.color = try { Color.parseColor(colour) } catch (_: Exception) { 0xFF1B6E63.toInt() }
    canvas.drawCircle(s / 2f, s / 2f, s / 2f, p)
    p.color = Color.WHITE
    p.textAlign = Paint.Align.CENTER
    p.textSize = s * .36f
    p.typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
    canvas.drawText(text, s / 2f, s / 2f - (p.descent() + p.ascent()) / 2, p)
    return b
  }

  /** Settings > Home screen widgets: Android asks where the widget goes. False: this home screen can't do it. */
  fun add(c: Context, kind: String): Boolean {
    if (Build.VERSION.SDK_INT < 26) return false
    val m = AppWidgetManager.getInstance(c) ?: return false
    return m.isRequestPinAppWidgetSupported && m.requestPinAppWidget(ComponentName(c, KINDS[kind] ?: return false), null, null)
  }

  // ---------------------------------------------------------------- holding the icon

  fun shortcuts(c: Context) {
    if (Build.VERSION.SDK_INT < 25) return
    val m = c.getSystemService(ShortcutManager::class.java) ?: return
    fun one(what: String, label: String, icon: Int, rank: Int) =
      ShortcutInfo.Builder(c, what).setShortLabel(label).setLongLabel(label).setIcon(Icon.createWithResource(c, icon)).setRank(rank).setIntent(intent(c, what)).build()
    try {
      m.setDynamicShortcuts(listOf(
        one("write", "Write an email", R.drawable.s_write, 0),
        one("search", "Search", R.drawable.s_search, 1),
        one("event", "New event", R.drawable.s_event, 2),
        one("note", "New note", R.drawable.s_note, 3),
      ))
    } catch (_: Exception) {
      // Android limits how often they may be set; the ones from before stay
    }
  }
}
