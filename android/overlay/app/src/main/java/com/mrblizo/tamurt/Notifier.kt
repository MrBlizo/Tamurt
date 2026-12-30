package com.mrblizo.tamurt

import android.Manifest
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.PowerManager
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.app.RemoteInput
import androidx.core.content.ContextCompat
import androidx.work.Constraints
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.NetworkType
import androidx.work.PeriodicWorkRequestBuilder
import androidx.work.WorkManager
import java.util.concurrent.TimeUnit
import java.util.concurrent.CountDownLatch
import java.lang.ref.WeakReference
import java.io.File
import android.net.Uri
import android.provider.OpenableColumns
import androidx.biometric.BiometricManager
import androidx.biometric.BiometricPrompt
import androidx.core.content.IntentCompat
import androidx.fragment.app.FragmentActivity
import org.json.JSONArray
import org.json.JSONObject

/** New-mail notifications and the scheduled background check, called from Rust (src/android.rs). */
object Notifier {
  const val MAIL = "mail"
  private const val CHECKING = "checking" // the channel of versions before 0.8, removed
  const val CONNECTION = "connection"
  const val CONNECTION_ID = 7
  private const val HEAD = "mail-account"
  const val OPEN_MAIL = "com.mrblizo.tamurt.OPEN_MAIL"
  const val MESSAGE = "message"
  const val ACCOUNT = "account"
  const val WHAT = "what"
  const val TYPED = "typed"
  const val KEY = "key"
  const val REPLY = "reply"
  const val OPEN_CALENDAR = "com.mrblizo.tamurt.OPEN_CALENDAR"
  const val OPEN_NOTE = "com.mrblizo.tamurt.OPEN_NOTE"
  /** A widget or a shortcut of the icon: "write", "search", "event", "note" and others follow (App.tsx). */
  const val GO = "com.mrblizo.tamurt.GO."
  private const val REMINDERS = "reminders"
  private const val UPDATES = "updates"
  private const val WORK = "tamurt-mail-check"
  private const val PREFS = "tamurt.background"
  private const val TAMURT_GREEN = 0xFF1B6E63.toInt()
  private var app: Context? = null

  fun init(context: Context) {
    app = context.applicationContext
    val nm = context.getSystemService(NotificationManager::class.java)
    if (Build.VERSION.SDK_INT >= 26) {
      nm.createNotificationChannel(NotificationChannel(MAIL, "New mail", NotificationManager.IMPORTANCE_HIGH).apply {
        description = "An alert for each new email (Primary or Focused only, unless you change it in Tamurt's settings)."
      })
      nm.createNotificationChannel(NotificationChannel(REMINDERS, "Reminders", NotificationManager.IMPORTANCE_HIGH).apply {
        description = "Events that are about to start, and emails you sent that nobody has answered."
        // a bell of its own, so an event doesn't sound like an email
        setSound(
          Uri.parse("android.resource://${context.packageName}/${R.raw.bell}"),
          android.media.AudioAttributes.Builder().setUsage(android.media.AudioAttributes.USAGE_NOTIFICATION_EVENT).setContentType(android.media.AudioAttributes.CONTENT_TYPE_SONIFICATION).build(),
        )
        enableVibration(true)
        vibrationPattern = longArrayOf(0, 350, 200, 350)
      })
      nm.createNotificationChannel(NotificationChannel(UPDATES, "New versions of Tamurt", NotificationManager.IMPORTANCE_DEFAULT).apply {
        description = "Tells you when a new version of Tamurt is out."
        setSound(null, null)
      })
      // versions before 0.8 had a louder "checking for mail" notice; its channel goes away
      nm.deleteNotificationChannel(CHECKING)
      nm.createNotificationChannel(NotificationChannel(CONNECTION, "Instant mail connection", NotificationManager.IMPORTANCE_MIN).apply {
        description = "Android shows this while Tamurt keeps its mail connection open. You can switch it off here: new mail still arrives instantly."
        setShowBadge(false)
        lockscreenVisibility = android.app.Notification.VISIBILITY_SECRET
        setSound(null, null)
        enableVibration(false)
      })
    }
  }

  private fun openApp(c: Context): PendingIntent =
    PendingIntent.getActivity(
      c, 0,
      Intent(c, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP),
      PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
    )

  /** Opens Tamurt on one email. */
  private fun openMail(c: Context, id: Int): PendingIntent =
    PendingIntent.getActivity(
      c, id,
      Intent(c, MainActivity::class.java).setAction(OPEN_MAIL).putExtra(MESSAGE, id)
        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP),
      PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
    )

  private fun button(c: Context, id: Int, account: Int, what: String, mutable: Boolean = false): PendingIntent {
    val i = Intent(c, MailActionReceiver::class.java).setAction("$what.$id").putExtra(MESSAGE, id).putExtra(ACCOUNT, account).putExtra(WHAT, what)
    // Android writes a typed reply into the intent, so that one must be changeable
    val kind = if (mutable && Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else if (mutable) 0 else PendingIntent.FLAG_IMMUTABLE
    return PendingIntent.getBroadcast(c, id, i, kind or PendingIntent.FLAG_UPDATE_CURRENT)
  }

  /** The channel for a sound. An account with a sound of its own has its own channel. */
  private fun channelFor(c: Context, account: Int, email: String, sound: String): String {
    if (sound == "default" || Build.VERSION.SDK_INT < 26) return MAIL
    val id = "$MAIL.$account.$sound"
    val nm = c.getSystemService(NotificationManager::class.java)
    if (nm.getNotificationChannel(id) != null) return id
    // a channel's sound can't be changed later: each sound gets a channel, and the old one goes
    nm.notificationChannels.filter { it.id.startsWith("$MAIL.$account.") }.forEach { nm.deleteNotificationChannel(it.id) }
    nm.createNotificationChannel(NotificationChannel(id, email.ifEmpty { "New mail" }, NotificationManager.IMPORTANCE_HIGH).apply {
      description = "New mail for this account. Choose its sound in Tamurt: Settings > Accounts."
      val raw = when (sound) {
        "soft" -> R.raw.soft
        "chime" -> R.raw.chime
        "bell" -> R.raw.bell
        "drop" -> R.raw.drop
        else -> 0
      }
      if (raw == 0) setSound(null, null)
      else setSound(
        Uri.parse("android.resource://${c.packageName}/$raw"),
        android.media.AudioAttributes.Builder().setUsage(android.media.AudioAttributes.USAGE_NOTIFICATION).setContentType(android.media.AudioAttributes.CONTENT_TYPE_SONIFICATION).build(),
      )
    })
    return id
  }

  private fun allowed(c: Context): Boolean =
    Build.VERSION.SDK_INT < 33 ||
      ContextCompat.checkSelfPermission(c, Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED

  private fun base(c: Context, channel: String) = NotificationCompat.Builder(c, channel)
    .setSmallIcon(R.drawable.ic_stat_tamurt)
    .setColor(TAMURT_GREEN)
    .setCategory(NotificationCompat.CATEGORY_EMAIL)
    .setPriority(NotificationCompat.PRIORITY_HIGH)
    .setAutoCancel(true)

  /** One new email, with Reply, Archive and Mark as read. */
  @JvmStatic
  fun show(id: Int, account: Int, email: String, title: String, body: String, sound: String, buttons: Boolean) {
    val c = app ?: return
    if (!allowed(c)) return
    val channel = channelFor(c, account, email, sound)
    val n = base(c, channel)
      // the Tamurt logo beside the text: phones that draw their own app icon show this one too
      .setLargeIcon(android.graphics.BitmapFactory.decodeResource(c.resources, R.mipmap.ic_launcher))
      .setContentTitle(title)
      .setContentText(body.lineSequence().firstOrNull() ?: "")
      .setStyle(NotificationCompat.BigTextStyle().bigText(body))
      .setSubText(email.ifEmpty { null })
      .setContentIntent(openMail(c, id))
      .setGroup("account.$account")
      .setDeleteIntent(button(c, id, account, "gone"))
      .setGroupAlertBehavior(NotificationCompat.GROUP_ALERT_CHILDREN)
    if (buttons) {
      val typed = RemoteInput.Builder(TYPED).setLabel("Reply").build()
      n.addAction(
        NotificationCompat.Action.Builder(0, "Reply", button(c, id, account, "reply", true))
          .addRemoteInput(typed).setAllowGeneratedReplies(false).setSemanticAction(NotificationCompat.Action.SEMANTIC_ACTION_REPLY).build(),
      )
      n.addAction(NotificationCompat.Action.Builder(0, "Archive", button(c, id, account, "archive")).setSemanticAction(NotificationCompat.Action.SEMANTIC_ACTION_ARCHIVE).build())
      n.addAction(NotificationCompat.Action.Builder(0, "Mark as read", button(c, id, account, "read")).setSemanticAction(NotificationCompat.Action.SEMANTIC_ACTION_MARK_AS_READ).build())
    }
    val head = base(c, channel)
      .setContentTitle(email.ifEmpty { "New mail" })
      .setStyle(NotificationCompat.InboxStyle().setSummaryText(email.ifEmpty { "New mail" }))
      .setContentIntent(openApp(c))
      .setGroup("account.$account")
      .setGroupSummary(true)
      .setGroupAlertBehavior(NotificationCompat.GROUP_ALERT_CHILDREN)
    try {
      val m = NotificationManagerCompat.from(c)
      m.notify(MAIL, id, n.build())
      m.notify(HEAD, account, head.build())
    } catch (_: SecurityException) {
    }
  }

  /** While a button's work waits for the network: the notification says so and has no buttons. */
  fun working(c: Context, id: Int, account: Int, text: String) {
    if (!allowed(c)) return
    try {
      NotificationManagerCompat.from(c).notify(
        MAIL, id,
        base(c, MAIL).setContentTitle(text).setSilent(true).setGroup("account.$account").setContentIntent(openMail(c, id)).build(),
      )
    } catch (_: SecurityException) {
    }
  }

  /** Takes an email's notification away, and its account's heading when it was the last one. */
  fun done(c: Context, id: Int, account: Int) {
    NotificationManagerCompat.from(c).cancel(MAIL, id)
    val nm = c.getSystemService(NotificationManager::class.java)
    val left = nm.activeNotifications.count { it.tag == MAIL && it.id != id && it.notification.group == "account.$account" }
    if (left == 0) nm.cancel(HEAD, account)
  }

  /** Account headings without emails under them go (an email was opened or swiped away). */
  fun tidy(c: Context) {
    android.os.Handler(android.os.Looper.getMainLooper()).postDelayed({
      val nm = c.getSystemService(NotificationManager::class.java)
      val now = nm.activeNotifications
      val full = now.filter { it.tag == MAIL }.map { it.notification.group }.toSet()
      now.filter { it.tag == HEAD && it.notification.group !in full }.forEach { nm.cancel(HEAD, it.id) }
    }, 400)
  }

  // ---------------------------------------------------------------- reminders

  private fun reminderButton(c: Context, key: String, what: String): PendingIntent =
    PendingIntent.getBroadcast(
      c, key.hashCode(),
      Intent(c, ReminderReceiver::class.java).setAction("$what.${key.hashCode()}").putExtra(KEY, key).putExtra(WHAT, what),
      PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
    )

  /** The note a reminder belongs to ("1798000000000|page:its id", src/notes.rs); empty for others. */
  private fun noteOf(key: String): String = key.substringAfter("|page:", "")

  /** An event that is about to start, a note, or a sent email nobody has answered (`waiting`, with its id). */
  @JvmStatic
  fun remind(key: String, title: String, text: String, join: String, buttons: String, mail: Int, waiting: Boolean, sound: Boolean) {
    val c = app ?: return
    if (!allowed(c)) return
    val flags = PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
    fun open(reply: Boolean): PendingIntent {
      val i = Intent(c, MainActivity::class.java).putExtra(KEY, key).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP)
      if (waiting) i.setAction(OPEN_MAIL).putExtra(MESSAGE, mail).putExtra(REPLY, reply) else i.setAction(if (key.endsWith("|morning")) GO + "today" else if (noteOf(key).isEmpty()) OPEN_CALENDAR else OPEN_NOTE)
      return PendingIntent.getActivity(c, if (reply) key.hashCode() + 1 else key.hashCode(), i, flags)
    }
    val n = base(c, REMINDERS).setCategory(NotificationCompat.CATEGORY_REMINDER).setContentTitle(title).setContentText(text)
      .setStyle(NotificationCompat.BigTextStyle().bigText(text)).setContentIntent(open(false))
      .setSilent(!sound)
    // swiped away: an event is over with, an email goes on waiting in Tamurt's list
    if (!waiting) n.setDeleteIntent(reminderButton(c, key, "dismiss"))
    val list = JSONArray(buttons)
    for (k in 0 until list.length()) {
      val label = list.getJSONArray(k).getString(0)
      val what = list.getJSONArray(k).getString(1)
      val go = when (what) {
        "reply" -> open(true)
        "join" -> if (join.startsWith("https://")) PendingIntent.getActivity(c, key.hashCode() + 2, Intent(Intent.ACTION_VIEW, Uri.parse(join)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK), flags) else continue
        else -> reminderButton(c, key, what)
      }
      n.addAction(NotificationCompat.Action.Builder(0, label, go).build())
    }
    try {
      NotificationManagerCompat.from(c).notify(REMINDERS, key.hashCode(), n.build())
    } catch (_: SecurityException) {
    }
  }

  /** A new version is out. The button (or a tap) downloads it in the browser, as in Settings. */
  @JvmStatic
  fun updateOut(version: String, url: String) {
    val c = app ?: return
    if (!allowed(c) || !url.startsWith("https://github.com/MrBlizo/Tamurt/releases/download/")) return
    val get = PendingIntent.getActivity(c, 2, Intent(Intent.ACTION_VIEW, Uri.parse(url)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK), PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
    val n = base(c, UPDATES).setCategory(NotificationCompat.CATEGORY_RECOMMENDATION).setPriority(NotificationCompat.PRIORITY_DEFAULT)
      .setContentTitle("Tamurt $version is out").setContentText("Tap to download it, then open the download to install it.")
      .setContentIntent(get).addAction(NotificationCompat.Action.Builder(0, "Download", get).build())
    try {
      NotificationManagerCompat.from(c).notify(UPDATES, 1, n.build())
    } catch (_: SecurityException) {
    }
  }

  @JvmStatic
  fun notificationsOn(): Boolean = app?.let { NotificationManagerCompat.from(it).areNotificationsEnabled() } ?: true

  @JvmStatic
  fun remindDone(key: String) {
    app?.let { NotificationManagerCompat.from(it).cancel(REMINDERS, key.hashCode()) }
  }

  /** Wakes Tamurt at the next reminder, on the minute even while the phone sleeps. */
  @JvmStatic
  fun alarmAt(ms: Long) {
    val c = app ?: return
    val am = c.getSystemService(android.app.AlarmManager::class.java) ?: return
    val p = PendingIntent.getBroadcast(c, 0, Intent(c, ReminderReceiver::class.java).setAction("alarm"), PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
    if (ms <= 0) {
      am.cancel(p)
      return
    }
    try {
      if (Build.VERSION.SDK_INT < 31 || am.canScheduleExactAlarms()) am.setExactAndAllowWhileIdle(android.app.AlarmManager.RTC_WAKEUP, ms, p)
      else am.setAndAllowWhileIdle(android.app.AlarmManager.RTC_WAKEUP, ms, p)
    } catch (_: SecurityException) {
      am.setAndAllowWhileIdle(android.app.AlarmManager.RTC_WAKEUP, ms, p)
    }
  }

  /** A button that couldn't do its work says why. */
  fun failed(c: Context, id: Int, why: String) {
    if (!allowed(c)) return
    try {
      NotificationManagerCompat.from(c).notify(
        MAIL, id,
        base(c, MAIL).setContentTitle("Tamurt couldn't do that").setContentText(why).setStyle(NotificationCompat.BigTextStyle().bigText(why)).setSilent(true).setContentIntent(openMail(c, id)).build(),
      )
    } catch (_: SecurityException) {
    }
  }

  /** Opens a link in the phone's browser (sign-in pages, links in emails). */
  @JvmStatic
  fun openUrl(url: String) {
    val c = app ?: return
    try {
      c.startActivity(Intent(Intent.ACTION_VIEW, android.net.Uri.parse(url)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    } catch (_: Exception) {
    }
  }


  fun backgroundOn(c: Context): Boolean = c.getSharedPreferences(PREFS, Context.MODE_PRIVATE).getBoolean("on", true)

  fun dbPath(c: Context): String? = c.getSharedPreferences(PREFS, Context.MODE_PRIVATE).getString("db", null)

  /** Rust tells where Tamurt's database is, for the background check. */
  @JvmStatic
  fun setDbPath(path: String) {
    val c = app ?: return
    c.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit().putString("db", path).apply()
  }

  fun instantOn(c: Context): Boolean = c.getSharedPreferences(PREFS, Context.MODE_PRIVATE).getBoolean("instant", true)

  /** Settings > "Instant new mail". */
  @JvmStatic
  fun setInstant(on: Boolean) {
    val c = app ?: return
    c.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit().putBoolean("instant", on).apply()
    if (on) startInstant(c) else c.stopService(Intent(c, MailService::class.java))
  }

  fun startInstant(c: Context) {
    try {
      ContextCompat.startForegroundService(c, Intent(c, MailService::class.java))
    } catch (_: Exception) {
      // Android may refuse while Tamurt is in the background; it starts when Tamurt opens
    }
  }

  private var hold: PowerManager.WakeLock? = null

  /** Keeps a sleeping phone awake for a moment: new mail is being fetched. */
  @JvmStatic
  fun awake(ms: Long) {
    val c = app ?: return
    synchronized(this) {
      val w = hold ?: c.getSystemService(PowerManager::class.java)?.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "tamurt:mail")?.apply { setReferenceCounted(false) } ?: return
      hold = w
      w.acquire(ms)
    }
  }

  /** The screen is on and the battery isn't being saved: new mail may be asked for often. */
  @JvmStatic
  fun inUse(): Boolean {
    val pm = app?.getSystemService(PowerManager::class.java) ?: return false
    return pm.isInteractive && !pm.isPowerSaveMode
  }

  /** What stands in the way of notifications that come on time, and the phone's clock, for the interface. */
  @JvmStatic
  fun phone(): String {
    val c = app ?: return "{}"
    val free = c.getSystemService(PowerManager::class.java)?.isIgnoringBatteryOptimizations(c.packageName) ?: true
    return JSONObject().put("free", free).put("xiaomi", xiaomi()).put("clock24", android.text.format.DateFormat.is24HourFormat(c)).toString()
  }

  private fun xiaomi(): Boolean = listOf(Build.MANUFACTURER, Build.BRAND).any { it.lowercase() in listOf("xiaomi", "redmi", "poco") }

  /** The first of these pages this phone has. */
  private fun openFirst(c: Context, vararg pages: Intent) {
    for (i in pages) {
      try {
        c.startActivity(i.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        return
      } catch (_: Exception) {
      }
    }
  }

  private fun noticeSettings(c: Context): Intent =
    if (Build.VERSION.SDK_INT >= 26) Intent(android.provider.Settings.ACTION_CHANNEL_NOTIFICATION_SETTINGS)
      .putExtra(android.provider.Settings.EXTRA_APP_PACKAGE, c.packageName)
      .putExtra(android.provider.Settings.EXTRA_CHANNEL_ID, CONNECTION)
    else Intent(android.provider.Settings.ACTION_APPLICATION_DETAILS_SETTINGS, android.net.Uri.parse("package:" + c.packageName))

  /** The silent notice of the instant connection; tapping it opens the switch that hides it. */
  fun connectionNotification(c: Context) =
    NotificationCompat.Builder(c, CONNECTION)
      .setSmallIcon(R.drawable.ic_stat_tamurt)
      .setColor(TAMURT_GREEN)
      .setContentTitle("New mail arrives instantly")
      .setContentText("Tap to hide this notice. Tamurt keeps working.")
      .setPriority(NotificationCompat.PRIORITY_MIN)
      .setVisibility(NotificationCompat.VISIBILITY_SECRET)
      .setSilent(true)
      .setShowWhen(false)
      .setOngoing(true)
      .setContentIntent(PendingIntent.getActivity(c, 1, noticeSettings(c).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK), PendingIntent.FLAG_IMMUTABLE))
      .build()

  /** Android settings pages for Tamurt: "notice" (hide the connection notice), "battery", "notifications". */
  @JvmStatic
  fun openSettings(which: String) {
    val c = app ?: return
    val own = Intent(android.provider.Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:" + c.packageName))
    // Android's own question "let the app always run in the background?"
    if (which == "allow") return openFirst(c, Intent(android.provider.Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, Uri.parse("package:" + c.packageName)), Intent(android.provider.Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS), own)
    // Xiaomi's lists of apps that may start by themselves, and may add to the home screen
    if (which == "autostart") return openFirst(c, Intent("miui.intent.action.OP_AUTO_START").addCategory(Intent.CATEGORY_DEFAULT), Intent().setClassName("com.miui.securitycenter", "com.miui.permcenter.autostart.AutoStartManagementActivity"), own)
    if (which == "shortcuts") return openFirst(c, Intent("miui.intent.action.APP_PERM_EDITOR").putExtra("extra_pkgname", c.packageName), own)
    val i = when (which) {
      "battery" -> Intent(android.provider.Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS)
      "notifications" ->
        if (Build.VERSION.SDK_INT >= 26) Intent(android.provider.Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(android.provider.Settings.EXTRA_APP_PACKAGE, c.packageName)
        else Intent(android.provider.Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:" + c.packageName))
      else -> noticeSettings(c)
    }
    try {
      c.startActivity(i.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    } catch (_: Exception) {
      c.startActivity(Intent(android.provider.Settings.ACTION_APPLICATION_DETAILS_SETTINGS, android.net.Uri.parse("package:" + c.packageName)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    }
  }

  /** Settings > "Check for new mail when Tamurt is closed". */
  @JvmStatic
  fun setBackground(on: Boolean) {
    val c = app ?: return
    c.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit().putBoolean("on", on).apply()
    schedule(c, on)
  }

  /** The periodic background check, run by Android's WorkManager: no lasting notification. */
  fun schedule(c: Context, on: Boolean) {
    val wm = WorkManager.getInstance(c)
    if (!on) {
      wm.cancelUniqueWork(WORK)
      return
    }
    val req = PeriodicWorkRequestBuilder<MailWorker>(15, TimeUnit.MINUTES)
      .setConstraints(Constraints.Builder().setRequiredNetworkType(NetworkType.CONNECTED).build())
      .build()
    wm.enqueueUniquePeriodicWork(WORK, ExistingPeriodicWorkPolicy.KEEP, req)
  }

  // ---------------------------------------------------------------- widgets (Widgets.kt)

  @JvmStatic
  fun hasWidgets(): Boolean = app?.let { Widgets.any(it) } ?: false

  @JvmStatic
  fun drawWidgets(content: String) {
    app?.let { Widgets.draw(it, content) }
  }

  /** Asks Android to put a widget on the home screen. */
  @JvmStatic
  fun addWidget(kind: String): Boolean = app?.let { Widgets.add(it, kind) } ?: false

  // ---------------------------------------------------------------- fingerprint / face unlock

  /** The screen Tamurt runs in (set by MainActivity); the prompt needs it. */
  var activity: WeakReference<FragmentActivity>? = null

  private fun authenticators() =
    if (Build.VERSION.SDK_INT >= 30) BiometricManager.Authenticators.BIOMETRIC_WEAK or BiometricManager.Authenticators.DEVICE_CREDENTIAL
    else BiometricManager.Authenticators.BIOMETRIC_WEAK

  @JvmStatic
  fun bioAvailable(): Boolean {
    val c = app ?: return false
    return BiometricManager.from(c).canAuthenticate(authenticators()) == BiometricManager.BIOMETRIC_SUCCESS
  }

  /** Shows Android's prompt and waits: 1 it's you, 0 cancelled or refused, -1 couldn't show. */
  @JvmStatic
  fun bioVerify(title: String): Int {
    val a = activity?.get() ?: return -1
    val done = CountDownLatch(1)
    var result = -1
    a.runOnUiThread {
      try {
        val prompt = BiometricPrompt(a, ContextCompat.getMainExecutor(a), object : BiometricPrompt.AuthenticationCallback() {
          override fun onAuthenticationSucceeded(r: BiometricPrompt.AuthenticationResult) { result = 1; done.countDown() }
          override fun onAuthenticationError(code: Int, msg: CharSequence) { result = 0; done.countDown() }
        })
        val info = BiometricPrompt.PromptInfo.Builder()
          .setTitle(title)
          .setSubtitle("Use your fingerprint, face or screen lock")
        if (Build.VERSION.SDK_INT >= 30) info.setAllowedAuthenticators(authenticators())
        else info.setAllowedAuthenticators(authenticators()).setNegativeButtonText("Use my Tamurt PIN")
        prompt.authenticate(info.build())
      } catch (_: Exception) {
        result = -1
        done.countDown()
      }
    }
    done.await(3, TimeUnit.MINUTES)
    return result
  }

  // ---------------------------------------------------------------- Share > Tamurt, mailto: links

  @Volatile private var shared: String? = null

  /** Keeps what another app shared (text, addresses, files copied into Tamurt's cache) for Rust. */
  fun receiveShare(c: Context, i: Intent?) {
    if (i == null) return
    val act = i.action ?: return
    if (act == OPEN_MAIL) {
      // a button that opens Tamurt leaves its notification there; a tap on it doesn't
      i.getStringExtra(KEY)?.let { remindDone(it) }
      shared = JSONObject().put("openMessage", i.getIntExtra(MESSAGE, 0)).put("reply", i.getBooleanExtra(REPLY, false)).toString()
      return
    }
    if (act.startsWith(GO)) {
      shared = JSONObject().put("go", act.removePrefix(GO)).toString()
      return
    }
    if (act == OPEN_NOTE) {
      shared = JSONObject().put("openNote", noteOf(i.getStringExtra(KEY) ?: "")).toString()
      return
    }
    if (act != Intent.ACTION_SEND && act != Intent.ACTION_SEND_MULTIPLE && act != Intent.ACTION_SENDTO && act != Intent.ACTION_VIEW) return
    val data = i.data
    if (act == Intent.ACTION_VIEW && data?.scheme != "mailto") return
    val o = JSONObject()
    val to = JSONArray()
    var subject = i.getStringExtra(Intent.EXTRA_SUBJECT) ?: ""
    var text = i.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString() ?: ""
    if (data?.scheme == "mailto") {
      val raw = data.toString().removePrefix("mailto:")
      raw.substringBefore('?').split(',').map { Uri.decode(it).trim() }.filter { it.isNotEmpty() }.forEach { to.put(it) }
      raw.substringAfter('?', "").split('&').forEach { kv ->
        val k = kv.substringBefore('=').lowercase()
        val v = Uri.decode(kv.substringAfter('=', ""))
        if (k == "subject" && subject.isEmpty()) subject = v
        if (k == "body" && text.isEmpty()) text = v
        if (k == "to") v.split(',').filter { it.isNotBlank() }.forEach { to.put(it.trim()) }
      }
    }
    i.getStringArrayExtra(Intent.EXTRA_EMAIL)?.forEach { to.put(it) }
    val uris = ArrayList<Uri>()
    if (act == Intent.ACTION_SEND) IntentCompat.getParcelableExtra(i, Intent.EXTRA_STREAM, Uri::class.java)?.let { uris.add(it) }
    if (act == Intent.ACTION_SEND_MULTIPLE) IntentCompat.getParcelableArrayListExtra(i, Intent.EXTRA_STREAM, Uri::class.java)?.let { uris.addAll(it) }
    val files = JSONArray()
    val dir = File(c.cacheDir, "shared").apply { mkdirs() }
    for ((n, u) in uris.withIndex()) {
      try {
        var name = "file-${n + 1}"
        c.contentResolver.query(u, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { cur ->
          if (cur.moveToFirst() && !cur.isNull(0)) name = cur.getString(0)
        }
        val out = File(dir, "${System.nanoTime()}-${name.replace('/', '_')}")
        c.contentResolver.openInputStream(u)?.use { input -> out.outputStream().use { input.copyTo(it) } } ?: continue
        files.put(JSONObject().put("path", out.absolutePath).put("name", name).put("mime", c.contentResolver.getType(u) ?: ""))
      } catch (_: Exception) {
        // a file the sharing app didn't let Tamurt read: left out
      }
    }
    o.put("to", to).put("subject", subject).put("text", text).put("files", files)
    // the second entry in Android's share list: "Note in Tamurt"
    if (i.component?.className?.endsWith(".NoteShare") == true) o.put("note", true)
    shared = o.toString()
  }

  /** A reminder was tapped: Tamurt opens on the calendar. */
  fun askCalendar() {
    shared = JSONObject().put("openCalendar", true).toString()
  }

  @JvmStatic
  fun takeShared(): String? {
    val s = shared
    shared = null
    return s
  }

  // ---------------------------------------------------------------- files and printing

  /**
   * Copies a file into the phone's Downloads and says where it is; with `open` another app shows
   * it. Null: it could not be saved. "?": saved, but nothing on the phone opens it.
   */
  @JvmStatic
  fun saveToDownloads(path: String, name: String, mime: String, open: Boolean): String? {
    val c = app ?: return null
    val ext = name.substringAfterLast('.', "").lowercase()
    val type = android.webkit.MimeTypeMap.getSingleton().getMimeTypeFromExtension(ext) ?: mime.ifEmpty { "application/octet-stream" }
    return try {
      val uri: Uri
      val said: String
      if (Build.VERSION.SDK_INT >= 29) {
        val r = c.contentResolver
        val v = android.content.ContentValues().apply {
          put(android.provider.MediaStore.MediaColumns.DISPLAY_NAME, name)
          put(android.provider.MediaStore.MediaColumns.MIME_TYPE, type)
          put(android.provider.MediaStore.MediaColumns.IS_PENDING, 1)
        }
        uri = r.insert(android.provider.MediaStore.Downloads.EXTERNAL_CONTENT_URI, v) ?: return null
        try {
          val out = r.openOutputStream(uri) ?: throw java.io.IOException("no stream")
          out.use { o -> File(path).inputStream().use { it.copyTo(o) } }
        } catch (e: Exception) {
          // half a file helps nobody
          r.delete(uri, null, null)
          throw e
        }
        v.clear()
        v.put(android.provider.MediaStore.MediaColumns.IS_PENDING, 0)
        r.update(uri, v, null, null)
        said = "Downloads"
      } else {
        // before Android 10 the shared folder needs a permission; Tamurt's own folder doesn't
        val dir = c.getExternalFilesDir(android.os.Environment.DIRECTORY_DOWNLOADS) ?: return null
        var f = File(dir, name)
        var n = 1
        while (f.exists()) f = File(dir, "${name.substringBeforeLast('.')} (${n++})" + if (ext.isEmpty()) "" else ".$ext")
        File(path).copyTo(f)
        uri = androidx.core.content.FileProvider.getUriForFile(c, c.packageName + ".fileprovider", f)
        said = f.absolutePath
      }
      if (open) {
        try {
          c.startActivity(Intent(Intent.ACTION_VIEW).setDataAndType(uri, type).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_GRANT_READ_URI_PERMISSION))
        } catch (_: android.content.ActivityNotFoundException) {
          return "?"
        }
      }
      said
    } catch (_: Exception) {
      null
    }
  }

  // held until Android has the page: the garbage collector would take the web page away while it prints
  private var printing: android.webkit.WebView? = null

  /** Opens Android's print page for an email ("Save as PDF" or a printer). Scripts are off. */
  @JvmStatic
  fun printHtml(title: String, html: String): Boolean {
    val a = activity?.get() ?: return false
    if (a.isFinishing) return false
    a.runOnUiThread {
      val w = android.webkit.WebView(a)
      w.settings.javaScriptEnabled = false
      w.settings.allowFileAccess = false
      w.settings.allowContentAccess = false
      w.webViewClient = object : android.webkit.WebViewClient() {
        override fun shouldOverrideUrlLoading(v: android.webkit.WebView, r: android.webkit.WebResourceRequest) = true
        private var asked = false
        override fun onPageFinished(v: android.webkit.WebView, url: String?) {
          if (asked) return
          asked = true
          val pm = a.getSystemService(Context.PRINT_SERVICE) as android.print.PrintManager
          pm.print(title, v.createPrintDocumentAdapter(title), android.print.PrintAttributes.Builder().setMediaSize(android.print.PrintAttributes.MediaSize.ISO_A4).build())
        }
      }
      printing = w
      w.loadDataWithBaseURL(null, html, "text/html", "utf-8", null)
    }
    return true
  }

  // ---------------------------------------------------------------- choosing a file, starting again

  /** Opens Android's file chooser; set by MainActivity, which gets the answer. */
  var chooser: (() -> Unit)? = null
  private var chosen: Uri? = null
  private var choosing: CountDownLatch? = null

  fun fileChosen(u: Uri?) {
    chosen = u
    choosing?.countDown()
  }

  /** Waits for the person to choose a file and copies it into Tamurt's cache. Null: cancelled, "!": can't be read. */
  @JvmStatic
  fun pickFile(): String? {
    val c = app ?: return "!"
    val a = activity?.get() ?: return "!"
    val open = chooser ?: return "!"
    val wait = CountDownLatch(1)
    chosen = null
    choosing = wait
    a.runOnUiThread {
      try {
        open()
      } catch (_: Exception) {
        wait.countDown()
      }
    }
    wait.await(15, TimeUnit.MINUTES)
    val u = chosen ?: return null
    return try {
      val dir = File(c.cacheDir, "restore").apply { deleteRecursively(); mkdirs() }
      val out = File(dir, "backup.tamurt")
      val i = c.contentResolver.openInputStream(u) ?: return "!"
      i.use { input -> out.outputStream().use { input.copyTo(it) } }
      out.absolutePath
    } catch (_: Exception) {
      "!"
    }
  }

  @JvmStatic
  fun restart() {
    val c = app ?: return
    c.stopService(Intent(c, MailService::class.java))
    val i = Intent(c, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK)
    (activity?.get() ?: c).startActivity(i)
    Runtime.getRuntime().exit(0)
  }
}
