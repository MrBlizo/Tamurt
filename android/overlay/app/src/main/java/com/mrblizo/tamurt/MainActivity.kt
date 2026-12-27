package com.mrblizo.tamurt

import android.Manifest
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import android.view.View
import android.webkit.WebView
import androidx.activity.OnBackPressedCallback
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.core.app.ActivityCompat
import androidx.core.content.ContextCompat
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat

class MainActivity : TauriActivity() {
  override fun onCreate(savedInstanceState: Bundle?) {
    // Before Rust starts: the key for saved passwords, and the notification channels.
    Notifier.init(this)
    Notifier.activity = java.lang.ref.WeakReference(this)
    Notifier.receiveShare(this, intent)
    // Android wants this set up before the screen is
    val choose = registerForActivityResult(ActivityResultContracts.OpenDocument()) { Notifier.fileChosen(it) }
    Notifier.chooser = { choose.launch(arrayOf("*/*")) }
    Native.setKey(KeyVault.dataKey(this))
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
    // Keep the page clear of the status bar, the navigation bar and the keyboard.
    val content = findViewById<View>(android.R.id.content)
    ViewCompat.setOnApplyWindowInsetsListener(content) { v, insets ->
      val bars = insets.getInsets(WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout())
      val ime = insets.getInsets(WindowInsetsCompat.Type.ime())
      v.setPadding(bars.left, bars.top, bars.right, maxOf(bars.bottom, ime.bottom))
      WindowInsetsCompat.CONSUMED
    }
    // Android 13+ asks once whether Tamurt may show notifications.
    if (Build.VERSION.SDK_INT >= 33 &&
      ContextCompat.checkSelfPermission(this, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
    ) {
      ActivityCompat.requestPermissions(this, arrayOf(Manifest.permission.POST_NOTIFICATIONS), 1)
    }
    openCalendar(intent)
    Widgets.shortcuts(this)
    testWidgets(intent)
    Notifier.schedule(this, Notifier.backgroundOn(this))
    if (Notifier.instantOn(this)) Notifier.startInstant(this)
  }

  // Share > Tamurt or a mailto: link while Tamurt is already open
  override fun onNewIntent(intent: android.content.Intent) {
    super.onNewIntent(intent)
    Notifier.receiveShare(this, intent)
    openCalendar(intent)
    testWidgets(intent)
  }

  // ---------------------------------------------------------------- the Back key

  private var page: WebView? = null

  /** The interface closes what is open (ui/src/back.ts); with nothing open, Tamurt goes to the background. */
  private val back = object : OnBackPressedCallback(true) {
    override fun handleOnBackPressed() {
      val w = page
      if (w == null) {
        moveTaskToBack(true)
        return
      }
      w.evaluateJavascript("!!(window.tamurtBack && window.tamurtBack())") { closed -> if (closed != "true") moveTaskToBack(true) }
    }
  }

  override fun onWebViewCreate(webView: WebView) {
    super.onWebViewCreate(webView)
    page = webView
  }

  override fun onResume() {
    super.onResume()
    Notifier.tidy(applicationContext)
    // the last one added is asked first
    back.remove()
    onBackPressedDispatcher.addCallback(this, back)
  }

  // on the way to the home screen: what was just read, written or planned stands in the widgets
  override fun onPause() {
    super.onPause()
    val c = applicationContext
    kotlin.concurrent.thread(name = "widgets") {
      Thread.sleep(400) // the last change is still being saved
      Widgets.refresh(c)
    }
  }

  /** Only in "Tamurt Test" (android.yml): the build's own check puts the widgets on the home screen. */
  private fun testWidgets(i: android.content.Intent?) {
    if (!packageName.endsWith(".test")) return
    i?.getStringExtra("sample")?.let { Widgets.sample = String(android.util.Base64.decode(it, android.util.Base64.DEFAULT)) }
    i?.getStringExtra("widget")?.let { Widgets.add(this, it) }
  }

  /** A reminder was tapped: the interface asks for this when it is ready (takeShared). */
  private fun openCalendar(i: android.content.Intent?) {
    if (i?.action == Notifier.OPEN_CALENDAR) Notifier.askCalendar()
  }
}
