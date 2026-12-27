package io.github.sairamg8.warpdrop

import android.Manifest
import android.app.Activity
import android.content.Intent
import android.net.Uri
import android.net.wifi.WifiManager
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.webkit.WebView
import androidx.activity.enableEdgeToEdge

class MainActivity : TauriActivity() {
  private var webView: WebView? = null
  private var multicastLock: WifiManager.MulticastLock? = null

  @Volatile
  private var pendingShared: String? = null

  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
    acquireMulticastLock()
    if (Build.VERSION.SDK_INT >= 33) {
      requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS)) { }
    }
    if (savedInstanceState == null) {
      SharedFiles.clearOld(this)
      handleShareIntent(intent)
    }
  }

  override fun onWebViewCreate(webView: WebView) {
    this.webView = webView
    webView.addJavascriptInterface(AndroidBridge(this), "WarpDropAndroidBridge")
  }

  override fun onNewIntent(intent: Intent) {
    super.onNewIntent(intent)
    setIntent(intent)
    handleShareIntent(intent)
  }

  override fun onDestroy() {
    multicastLock?.let { if (it.isHeld) it.release() }
    multicastLock = null
    super.onDestroy()
  }

  /** Android drops UDP multicast/broadcast unless a multicast lock is held. */
  private fun acquireMulticastLock() {
    val wifi = applicationContext.getSystemService(WIFI_SERVICE) as? WifiManager ?: return
    multicastLock = wifi.createMulticastLock("warpdrop-discovery").apply {
      setReferenceCounted(false)
      acquire()
    }
  }

  private fun handleShareIntent(intent: Intent?) {
    val uris = SharedFiles.urisFromIntent(intent)
    if (uris.isNotEmpty()) importInBackground(uris)
  }

  private fun importInBackground(uris: List<Uri>) {
    Thread {
      val path = try {
        SharedFiles.importUris(this, uris)
      } catch (_: Exception) {
        null
      } ?: return@Thread
      pendingShared = path
      runOnUiThread {
        webView?.evaluateJavascript(
          "window.WarpDropAndroid && window.WarpDropAndroid.onShared()", null
        )
      }
    }.start()
  }

  fun consumeSharedPath(): String? {
    val path = pendingShared
    pendingShared = null
    return path
  }

  fun defaultDir(): String {
    val dir = getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS) ?: filesDir
    dir.mkdirs()
    return dir.absolutePath
  }

  fun pickFiles() {
    val pick = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
      addCategory(Intent.CATEGORY_OPENABLE)
      type = "*/*"
      putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true)
    }
    launchActivityForResult(pick) { result ->
      val data = result?.data
      if (result?.resultCode != Activity.RESULT_OK || data == null) return@launchActivityForResult
      val clip = data.clipData
      val uris = if (clip != null) {
        (0 until clip.itemCount).map { clip.getItemAt(it).uri }
      } else {
        listOfNotNull(data.data)
      }
      importInBackground(uris)
    }
  }
}
