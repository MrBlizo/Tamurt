package com.mrblizo.tamurt

/** Tamurt's Rust side (src/android.rs). */
object Native {
  init {
    System.loadLibrary("tamurt_lib")
  }

  /** Hands Rust the data key that encrypts passwords and sign-in tokens. */
  @JvmStatic external fun setKey(key: ByteArray)

  /** Checks each Inbox once (the scheduled background check); returns how many new emails. */
  @JvmStatic external fun checkMail(dbPath: String): Int

  /** Listens to every Inbox from now on (src/watch.rs), with or without Tamurt's window. */
  @JvmStatic external fun listen(dbPath: String)

  /** Each open connection asks its server now whether something came in. */
  @JvmStatic external fun nudge()

  /** A notification's button ("reply", "archive", "read"); returns what went wrong, or "". */
  @JvmStatic external fun mailAction(dbPath: String, id: Int, what: String, text: String, token: String): String

  /** Announces the event reminders that are due and sets the next alarm; first answers one, when `key` says which. */
  @JvmStatic external fun reminders(dbPath: String, key: String, what: String)

  /** What the home screen widgets show, as JSON (src/widgets.rs); "" when it can't be read. */
  @JvmStatic external fun widgets(dbPath: String): String

  /** A task was ticked in the widget (src/widgets.rs tick_task). */
  @JvmStatic external fun taskDone(dbPath: String, id: Int)

  /** Brings the accounts' calendars and tasks up to date. */
  @JvmStatic external fun syncTasks(dbPath: String)
}
