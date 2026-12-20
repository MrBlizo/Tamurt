package com.mrblizo.tamurt

import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import androidx.core.app.ServiceCompat

/**
 * Keeps Tamurt's process alive with the window closed, so its mail engine
 * (Rust threads: instant push and regular checks) carries on and new mail
 * still brings a notification. It does no work of its own.
 */
class MailService : Service() {
  override fun onBind(intent: Intent?): IBinder? = null

  override fun onCreate() {
    super.onCreate()
    Notifier.init(this)
  }

  override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
    val type = if (Build.VERSION.SDK_INT >= 34) ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE else 0
    ServiceCompat.startForeground(this, 1, Notifier.checkingNotification(this), type)
    return START_STICKY
  }
}
