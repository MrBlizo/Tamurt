package com.mrblizo.tamurt

import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder

/**
 * Instant new mail: while this runs Android doesn't freeze Tamurt, so the mail engine's
 * open connections (IMAP IDLE) hear about new mail within seconds, like Gmail. Android
 * requires a notice for it; Tamurt's is silent, hidden from the lock screen, and tapping
 * it opens the switch that hides it (on Android 13+ the connection keeps running).
 */
class MailService : Service() {
  override fun onBind(intent: Intent?): IBinder? = null

  override fun onCreate() {
    super.onCreate()
    Notifier.init(this)
  }

  override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
    val n = Notifier.connectionNotification(this)
    if (Build.VERSION.SDK_INT >= 34) startForeground(Notifier.CONNECTION_ID, n, ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE)
    else startForeground(Notifier.CONNECTION_ID, n)
    return START_STICKY
  }
}
