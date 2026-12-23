package com.mrblizo.tamurt

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import androidx.core.app.RemoteInput
import androidx.work.Constraints
import androidx.work.Data
import androidx.work.ExistingWorkPolicy
import androidx.work.NetworkType
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.Worker
import androidx.work.WorkerParameters

/** Reply, Archive or Mark as read was pressed in a new-mail notification. */
class MailActionReceiver : BroadcastReceiver() {
  override fun onReceive(c: Context, i: Intent) {
    val id = i.getIntExtra(Notifier.MESSAGE, 0)
    val account = i.getIntExtra(Notifier.ACCOUNT, 0)
    val what = i.getStringExtra(Notifier.WHAT) ?: return
    if (id == 0) return
    val typed = RemoteInput.getResultsFromIntent(i)?.getCharSequence(Notifier.TYPED)?.toString() ?: ""
    if (what == "reply") {
      // Android shows a spinner until the notification changes
      if (typed.isBlank()) return
      Notifier.working(c, id, account, "Sending your reply...")
    } else {
      Notifier.done(c, id, account)
    }
    // Android's own queue: the work happens as soon as there is a network, also after a restart
    val work = OneTimeWorkRequestBuilder<MailActionWorker>()
      .setConstraints(Constraints.Builder().setRequiredNetworkType(NetworkType.CONNECTED).build())
      .setInputData(Data.Builder().putInt(Notifier.MESSAGE, id).putInt(Notifier.ACCOUNT, account).putString(Notifier.WHAT, what).putString(Notifier.TYPED, typed.take(5000)).build())
      .build()
    WorkManager.getInstance(c).enqueueUniqueWork("tamurt-$what-$id", ExistingWorkPolicy.KEEP, work)
  }
}

/** Does what the button said (src/notify.rs act) and waits until the mail server has it. */
class MailActionWorker(context: Context, params: WorkerParameters) : Worker(context, params) {
  override fun doWork(): Result {
    val c = applicationContext
    val id = inputData.getInt(Notifier.MESSAGE, 0)
    val what = inputData.getString(Notifier.WHAT) ?: return Result.success()
    val db = Notifier.dbPath(c) ?: return Result.success()
    Notifier.init(c)
    Native.setKey(KeyVault.dataKey(c))
    val problem = Native.mailAction(db, id, what, inputData.getString(Notifier.TYPED) ?: "")
    if (problem.isEmpty()) Notifier.done(c, id, inputData.getInt(Notifier.ACCOUNT, 0)) else Notifier.failed(c, id, problem)
    return Result.success()
  }
}
