package com.mrblizo.tamurt

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import androidx.core.app.RemoteInput
import androidx.work.Constraints
import androidx.work.Data
import androidx.work.ExistingWorkPolicy
import androidx.work.ForegroundInfo
import androidx.work.NetworkType
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.OutOfQuotaPolicy
import androidx.work.WorkManager
import androidx.work.Worker
import androidx.work.WorkerParameters
import java.util.UUID
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread

/**
 * Reply, Archive or Mark as read was pressed in a new-mail notification.
 *
 * The work starts at once, in this process. Android's own queue has it too, for when the
 * process ends too early or there is no network; phones that save battery hard (Xiaomi and
 * others) can hold that queue back for hours, so it is never the only way. The token makes
 * sure that whichever comes second does nothing.
 */
class MailActionReceiver : BroadcastReceiver() {
  override fun onReceive(context: Context, i: Intent) {
    val c = context.applicationContext
    val id = i.getIntExtra(Notifier.MESSAGE, 0)
    val account = i.getIntExtra(Notifier.ACCOUNT, 0)
    val what = i.getStringExtra(Notifier.WHAT) ?: return
    if (what == "gone") {
      // the email's notification was swiped away
      Notifier.tidy(c)
      return
    }
    if (id == 0) return
    val typed = (RemoteInput.getResultsFromIntent(i)?.getCharSequence(Notifier.TYPED)?.toString() ?: "").take(5000)
    if (what == "reply") {
      // Android shows a spinner until the notification changes
      if (typed.isBlank()) return
      Notifier.working(c, id, account, "Sending your reply...")
    } else {
      Notifier.done(c, id, account)
    }
    val token = UUID.randomUUID().toString()
    val work = OneTimeWorkRequestBuilder<MailActionWorker>()
      .setConstraints(Constraints.Builder().setRequiredNetworkType(NetworkType.CONNECTED).build())
      .setExpedited(OutOfQuotaPolicy.RUN_AS_NON_EXPEDITED_WORK_REQUEST)
      .setInputData(Data.Builder().putInt(Notifier.MESSAGE, id).putInt(Notifier.ACCOUNT, account).putString(Notifier.WHAT, what).putString(Notifier.TYPED, typed).putString(TOKEN, token).build())
      .build()
    WorkManager.getInstance(c).enqueueUniqueWork("tamurt-$token", ExistingWorkPolicy.KEEP, work)
    val hold = goAsync()
    val worker = thread(name = "mail-action") { runAction(c, id, account, what, typed, token) }
    // Android gives a receiver about ten seconds; a slow server is waited for after that,
    // while the instant connection's service keeps Tamurt running
    thread(name = "mail-action-hold") {
      worker.join(8500)
      hold.finish()
    }
  }

  companion object {
    const val TOKEN = "token"

    /** Does what the button said (src/notify.rs act) and waits until the mail server has it. */
    fun runAction(c: Context, id: Int, account: Int, what: String, typed: String, token: String) {
      val db = Notifier.dbPath(c) ?: return
      Notifier.init(c)
      Native.setKey(KeyVault.dataKey(c))
      val problem = Native.mailAction(db, id, what, typed, token)
      Widgets.refresh(c)
      if (problem.isEmpty()) Notifier.done(c, id, account) else Notifier.failed(c, id, problem)
    }
  }
}

/** The same from Android's queue. */
class MailActionWorker(context: Context, params: WorkerParameters) : Worker(context, params) {
  override fun doWork(): Result {
    val what = inputData.getString(Notifier.WHAT) ?: return Result.success()
    MailActionReceiver.runAction(
      applicationContext, inputData.getInt(Notifier.MESSAGE, 0), inputData.getInt(Notifier.ACCOUNT, 0),
      what, inputData.getString(Notifier.TYPED) ?: "", inputData.getString(MailActionReceiver.TOKEN) ?: "",
    )
    return Result.success()
  }

  // Android 11 and older run urgent work behind a notice
  override fun getForegroundInfo(): ForegroundInfo {
    Notifier.init(applicationContext)
    return ForegroundInfo(Notifier.CONNECTION_ID + 1, Notifier.connectionNotification(applicationContext))
  }
}

/** An event reminder: its alarm rang, a button was pressed, or the phone restarted (alarms are lost then). */
class ReminderReceiver : BroadcastReceiver() {
  override fun onReceive(context: Context, i: Intent) {
    val c = context.applicationContext
    val key = i.getStringExtra(Notifier.KEY) ?: ""
    val what = i.getStringExtra(Notifier.WHAT) ?: ""
    if (key.isNotEmpty()) Notifier.remindDone(key)
    // the phone restarted or Tamurt was updated: new mail comes in again without opening it
    if (i.action == Intent.ACTION_BOOT_COMPLETED || i.action == Intent.ACTION_MY_PACKAGE_REPLACED) {
      if (Notifier.dbPath(c) != null && Notifier.instantOn(c)) {
        Notifier.init(c)
        Notifier.startInstant(c)
        MailAlarm.next(c)
      }
    }
    val hold = goAsync()
    val worker = thread(name = "reminders") { ring(c, key, what) }
    thread(name = "reminders-hold") {
      worker.join(TimeUnit.SECONDS.toMillis(8))
      hold.finish()
    }
  }

  companion object {
    fun ring(c: Context, key: String = "", what: String = "") {
      val db = Notifier.dbPath(c) ?: return // Tamurt hasn't been opened yet
      Notifier.init(c)
      Native.setKey(KeyVault.dataKey(c))
      Native.reminders(db, key, what)
    }
  }
}
