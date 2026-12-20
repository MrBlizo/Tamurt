package com.mrblizo.tamurt

import android.Manifest
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat

/** New-mail notifications and the background service, called from Rust (src/android.rs). */
object Notifier {
  const val MAIL = "mail"
  const val CHECKING = "checking"
  private const val PREFS = "tamurt.background"
  private var app: Context? = null
  private var next = 100

  fun init(context: Context) {
    app = context.applicationContext
    val nm = context.getSystemService(NotificationManager::class.java)
    if (Build.VERSION.SDK_INT >= 26) {
      nm.createNotificationChannel(NotificationChannel(MAIL, "New mail", NotificationManager.IMPORTANCE_HIGH).apply {
        description = "An alert for each new email (Primary or Focused only, unless you change it in Tamurt's settings)."
      })
      nm.createNotificationChannel(NotificationChannel(CHECKING, "Checking for mail", NotificationManager.IMPORTANCE_MIN).apply {
        description = "A quiet note while Tamurt keeps checking for new mail with the app closed."
        setShowBadge(false)
      })
    }
  }

  private fun openApp(c: Context): PendingIntent =
    PendingIntent.getActivity(
      c, 0,
      Intent(c, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP),
      PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
    )

  @JvmStatic
  fun show(title: String, body: String) {
    val c = app ?: return
    if (Build.VERSION.SDK_INT >= 33 &&
      ContextCompat.checkSelfPermission(c, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
    ) return
    val n = NotificationCompat.Builder(c, MAIL)
      .setSmallIcon(R.mipmap.ic_launcher)
      .setContentTitle(title)
      .setContentText(body.lineSequence().firstOrNull() ?: "")
      .setStyle(NotificationCompat.BigTextStyle().bigText(body))
      .setCategory(NotificationCompat.CATEGORY_EMAIL)
      .setPriority(NotificationCompat.PRIORITY_HIGH)
      .setContentIntent(openApp(c))
      .setAutoCancel(true)
      .build()
    try {
      NotificationManagerCompat.from(c).notify(next++, n)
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

  /** Hands a downloaded Tamurt update to Android's installer, which asks to confirm. */
  @JvmStatic
  fun installApk(path: String) {
    val c = app ?: return
    val uri = androidx.core.content.FileProvider.getUriForFile(c, c.packageName + ".fileprovider", java.io.File(path))
    val i = Intent(Intent.ACTION_VIEW)
      .setDataAndType(uri, "application/vnd.android.package-archive")
      .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
    c.startActivity(i)
  }

  fun backgroundOn(c: Context): Boolean = c.getSharedPreferences(PREFS, Context.MODE_PRIVATE).getBoolean("on", true)

  @JvmStatic
  fun setBackground(on: Boolean) {
    val c = app ?: return
    c.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit().putBoolean("on", on).apply()
    if (on) startService(c) else c.stopService(Intent(c, MailService::class.java))
  }

  fun startService(c: Context) {
    try {
      ContextCompat.startForegroundService(c, Intent(c, MailService::class.java))
    } catch (_: Exception) {
      // Android may refuse while the app is in the background; it starts next time Tamurt opens.
    }
  }

  fun checkingNotification(c: Context) =
    NotificationCompat.Builder(c, CHECKING)
      .setSmallIcon(R.mipmap.ic_launcher)
      .setContentTitle("Tamurt is checking for new mail")
      .setContentText("You can turn this off in Tamurt's settings.")
      .setPriority(NotificationCompat.PRIORITY_MIN)
      .setOngoing(true)
      .setContentIntent(openApp(c))
      .build()
}
