package com.mrblizo.tamurt

import android.app.AlarmManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import android.os.SystemClock
import kotlin.concurrent.thread

/**
 * Instant new mail: while this runs Android doesn't freeze Tamurt, and Rust listens to each
 * Inbox (src/watch.rs, IMAP IDLE), so new mail is announced within seconds, like Gmail. That
 * needs no window: Android can start this service alone, after a restart of the phone too.
 * Android requires a notice for it; Tamurt's is silent, hidden from the lock screen, and tapping
 * it opens the switch that hides it (on Android 13+ the connection keeps running).
 */
class MailService : Service() {
  override fun onBind(intent: Intent?): IBinder? = null

  override fun onCreate() {
    super.onCreate()
    Notifier.init(this)
    registerReceiver(screen, IntentFilter(Intent.ACTION_SCREEN_ON)) // sent by Android alone
  }

  /** Somebody picks the phone up: what came in meanwhile is there at once. */
  private val screen = object : BroadcastReceiver() {
    override fun onReceive(context: Context, i: Intent) {
      thread(name = "screen-on") { try { Native.nudge() } catch (_: Throwable) {} }
    }
  }

  override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
    val n = Notifier.connectionNotification(this)
    if (Build.VERSION.SDK_INT >= 34) startForeground(Notifier.CONNECTION_ID, n, ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE)
    else startForeground(Notifier.CONNECTION_ID, n)
    thread(name = "listen") { listen(applicationContext) }
    MailAlarm.next(this)
    return START_STICKY
  }

  override fun onDestroy() {
    try { unregisterReceiver(screen) } catch (_: IllegalArgumentException) {}
    MailAlarm.stop(this)
    super.onDestroy()
  }

  companion object {
    /** Listens to the accounts from now on; when that is happening already, nothing changes. */
    fun listen(c: Context) {
      val db = Notifier.dbPath(c) ?: return // Tamurt hasn't been opened yet
      Notifier.init(c)
      Native.setKey(KeyVault.dataKey(c))
      Native.listen(db)
      android.util.Log.i("Tamurt", "listening for new mail")
    }
  }
}

/**
 * A sleeping phone counts no time, and a mobile network forgets a connection that was silent for
 * long: new mail would then wait until somebody picks the phone up. So every few minutes the
 * phone wakes for a moment and each connection asks its server whether something came in.
 */
class MailAlarm : BroadcastReceiver() {
  override fun onReceive(context: Context, i: Intent) {
    val c = context.applicationContext
    if (!Notifier.instantOn(c)) return
    next(c)
    Notifier.init(c)
    Notifier.awake(20_000)
    // Android may have stopped the service meanwhile
    Notifier.startInstant(c)
    val hold = goAsync()
    thread(name = "mail-alarm") {
      try {
        MailService.listen(c)
        Native.nudge()
      } finally {
        hold.finish()
      }
    }
  }

  companion object {
    /** Android lets a sleeping phone wake up no more often than about this. */
    private const val EVERY = 9 * 60_000L

    private fun intent(c: Context) =
      PendingIntent.getBroadcast(c, 2, Intent(c, MailAlarm::class.java), PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)

    fun next(c: Context) {
      val am = c.getSystemService(AlarmManager::class.java) ?: return
      val at = SystemClock.elapsedRealtime() + EVERY
      try {
        if (Build.VERSION.SDK_INT < 31 || am.canScheduleExactAlarms()) am.setExactAndAllowWhileIdle(AlarmManager.ELAPSED_REALTIME_WAKEUP, at, intent(c))
        else am.setAndAllowWhileIdle(AlarmManager.ELAPSED_REALTIME_WAKEUP, at, intent(c))
      } catch (_: SecurityException) {
        am.setAndAllowWhileIdle(AlarmManager.ELAPSED_REALTIME_WAKEUP, at, intent(c))
      }
    }

    fun stop(c: Context) {
      // the switch in Settings ends the service; when Android does, the alarm brings it back
      if (!Notifier.instantOn(c)) c.getSystemService(AlarmManager::class.java)?.cancel(intent(c))
    }
  }
}
