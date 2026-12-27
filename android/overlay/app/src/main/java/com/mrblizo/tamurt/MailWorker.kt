package com.mrblizo.tamurt

import android.content.Context
import androidx.work.Worker
import androidx.work.WorkerParameters

/**
 * Android's scheduled background work (about every 15 minutes, when online), with
 * Tamurt closed: Rust checks each Inbox once and posts a notification for new mail
 * (src/engine.rs check_once). Nothing stays in the notification shade.
 */
class MailWorker(context: Context, params: WorkerParameters) : Worker(context, params) {
  override fun doWork(): Result {
    val c = applicationContext
    val db = Notifier.dbPath(c) ?: return Result.success() // Tamurt hasn't been opened yet
    Notifier.init(c)
    Native.setKey(KeyVault.dataKey(c))
    Native.checkMail(db)
    // a synced calendar can have new reminders, and an alarm may have been lost
    ReminderReceiver.ring(c)
    Widgets.refresh(c)
    return Result.success()
  }
}
