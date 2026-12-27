package io.github.sairamg8.warpdrop

import android.Manifest
import android.app.Activity
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Color
import android.net.Uri
import android.net.wifi.WifiManager
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.provider.Settings
import android.view.View
import android.webkit.WebView
import androidx.activity.enableEdgeToEdge
import androidx.core.content.ContextCompat
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import org.json.JSONArray
import org.json.JSONObject
import java.io.File

class MainActivity : TauriActivity() {
  private var webView: WebView? = null
  private var multicastLock: WifiManager.MulticastLock? = null

  @Volatile
  private var pendingShared: List<String> = emptyList()

  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
    applySystemBarInsets()
    acquireMulticastLock()
    if (Build.VERSION.SDK_INT >= 33) {
      requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS)) { }
    }
    if (savedInstanceState == null) {
      SharedFiles.clearOld(this)
      handleShareIntent(intent)
    }
  }

  private fun applySystemBarInsets() {
    val bg = Color.parseColor("#0b0f17")
    val content = findViewById<View>(android.R.id.content)
    content.setBackgroundColor(bg)
    window.decorView.setBackgroundColor(bg)
    val ctrl = WindowInsetsControllerCompat(window, window.decorView)
    ctrl.isAppearanceLightStatusBars = false
    ctrl.isAppearanceLightNavigationBars = false
    ViewCompat.setOnApplyWindowInsetsListener(content) { v, insets ->
      val bars = insets.getInsets(
        WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout()
      )
      v.setPadding(bars.left, bars.top, bars.right, bars.bottom)
      insets
    }
    ViewCompat.requestApplyInsets(content)
  }

  override fun onWebViewCreate(webView: WebView) {
    this.webView = webView
    webView.setBackgroundColor(Color.parseColor("#0b0f17"))
    webView.addJavascriptInterface(AndroidBridge(this), "WarpDropAndroidBridge")
  }

  override fun onResume() {
    super.onResume()
    runOnUiThread {
      webView?.evaluateJavascript(
        "window.WarpDropAndroid && window.WarpDropAndroid.onResume()", null
      )
    }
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
      val paths = try {
        SharedFiles.importUrisList(this, uris)
      } catch (_: Exception) {
        emptyList()
      }
      if (paths.isEmpty()) return@Thread
      pendingShared = paths
      runOnUiThread {
        webView?.evaluateJavascript(
          "window.WarpDropAndroid && window.WarpDropAndroid.onShared()", null
        )
      }
    }.start()
  }

  fun consumeSharedPath(): String? {
    val first = pendingShared.firstOrNull()
    pendingShared = emptyList()
    return first
  }

  fun consumeSharedPathsJson(): String {
    val arr = JSONArray()
    pendingShared.forEach { arr.put(it) }
    pendingShared = emptyList()
    return arr.toString()
  }

  fun defaultDir(): String {
    val dir = getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS) ?: filesDir
    dir.mkdirs()
    return dir.absolutePath
  }

  fun hasAllFilesAccess(): Boolean =
    if (Build.VERSION.SDK_INT >= 30) {
      Environment.isExternalStorageManager()
    } else {
      ContextCompat.checkSelfPermission(this, Manifest.permission.READ_EXTERNAL_STORAGE) ==
        PackageManager.PERMISSION_GRANTED
    }

  fun requestAllFilesAccess() {
    if (Build.VERSION.SDK_INT >= 30) {
      val intent = try {
        Intent(
          Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION,
          Uri.parse("package:$packageName")
        )
      } catch (_: Exception) {
        Intent(Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION)
      }
      try {
        startActivity(intent)
      } catch (_: Exception) {
        startActivity(Intent(Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION))
      }
    } else {
      requestPermissions(
        arrayOf(
          Manifest.permission.READ_EXTERNAL_STORAGE,
          Manifest.permission.WRITE_EXTERNAL_STORAGE
        )
      ) { }
    }
  }

  fun storageRootsJson(): String {
    val arr = JSONArray()
    if (hasAllFilesAccess()) {
      val internal = File("/storage/emulated/0")
      if (internal.isDirectory) {
        arr.put(rootJson("internal", "Internal Storage", internal.absolutePath))
      }
      val storageDir = File("/storage")
      storageDir.listFiles()?.forEach { child ->
        val name = child.name
        if (name != "emulated" && name != "self" && !name.startsWith(".") && child.isDirectory) {
          arr.put(rootJson("ext-$name", "SD ($name)", child.absolutePath))
        }
      }
    }
    arr.put(rootJson("downloads", "App Downloads", defaultDir()))
    return arr.toString()
  }

  private fun rootJson(id: String, label: String, path: String) =
    JSONObject().put("id", id).put("label", label).put("path", path)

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
