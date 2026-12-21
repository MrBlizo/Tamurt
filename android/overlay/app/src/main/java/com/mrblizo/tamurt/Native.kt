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
}
