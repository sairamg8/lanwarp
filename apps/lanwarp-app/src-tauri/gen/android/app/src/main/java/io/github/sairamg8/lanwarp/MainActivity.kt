package io.github.sairamg8.lanwarp

import android.Manifest
import android.app.Activity
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Color
import android.net.ConnectivityManager
import android.net.Uri
import android.net.wifi.WifiManager
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.provider.DocumentsContract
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
import java.net.Inet4Address

private const val PERM_LOCAL_NETWORK = "android.permission.ACCESS_LOCAL_NETWORK"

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
    requestStartupPermissions()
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
    webView.addJavascriptInterface(AndroidBridge(this), "LanWarpAndroidBridge")
  }

  override fun onResume() {
    super.onResume()
    runOnUiThread {
      webView?.evaluateJavascript(
        "window.LanWarpAndroid && window.LanWarpAndroid.onResume()", null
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
    multicastLock = wifi.createMulticastLock("lanwarp-discovery").apply {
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
          "window.LanWarpAndroid && window.LanWarpAndroid.onShared()", null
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

  fun defaultDir(): String = AndroidStorage.defaultDir(this, hasAllFilesAccess())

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

  fun storageRootsJson(): String = AndroidStorage.storageRootsJson(this, hasAllFilesAccess())

  private fun requestStartupPermissions() {
    val needed = mutableListOf<String>()
    if (Build.VERSION.SDK_INT >= 33 &&
      ContextCompat.checkSelfPermission(this, Manifest.permission.POST_NOTIFICATIONS) !=
        PackageManager.PERMISSION_GRANTED
    ) {
      needed.add(Manifest.permission.POST_NOTIFICATIONS)
    }
    if (Build.VERSION.SDK_INT >= 37 && !hasLocalNetworkAccess()) {
      needed.add(PERM_LOCAL_NETWORK)
    }
    if (needed.isNotEmpty()) {
      requestPermissions(needed.toTypedArray()) { notifyResume() }
    }
  }

  private fun notifyResume() {
    runOnUiThread {
      webView?.evaluateJavascript(
        "window.LanWarpAndroid && window.LanWarpAndroid.onResume()", null
      )
    }
  }

  fun hasLocalNetworkAccess(): Boolean =
    Build.VERSION.SDK_INT < 37 ||
      ContextCompat.checkSelfPermission(this, PERM_LOCAL_NETWORK) ==
        PackageManager.PERMISSION_GRANTED

  fun requestLocalNetworkAccess() {
    if (Build.VERSION.SDK_INT >= 37) {
      requestPermissions(arrayOf(PERM_LOCAL_NETWORK)) { notifyResume() }
    }
  }

  fun lanBroadcastAddrsJson(): String {
    val arr = JSONArray()
    try {
      val cm = getSystemService(ConnectivityManager::class.java) ?: return "[]"
      val props = cm.getLinkProperties(cm.activeNetwork) ?: return "[]"
      for (link in props.linkAddresses) {
        val addr = link.address
        val prefix = link.prefixLength
        if (addr !is Inet4Address || addr.isLoopbackAddress || prefix !in 1..31) continue
        val b = addr.address
        val ipBits = ((b[0].toInt() and 0xFF) shl 24) or
          ((b[1].toInt() and 0xFF) shl 16) or
          ((b[2].toInt() and 0xFF) shl 8) or
          (b[3].toInt() and 0xFF)
        val mask = (-1) shl (32 - prefix)
        val bc = ipBits or mask.inv()
        arr.put("${(bc ushr 24) and 0xFF}.${(bc ushr 16) and 0xFF}.${(bc ushr 8) and 0xFF}.${bc and 0xFF}")
      }
    } catch (_: Exception) {
      return "[]"
    }
    return arr.toString()
  }

  fun pickFolder() {
    val pick = Intent(Intent.ACTION_OPEN_DOCUMENT_TREE).apply {
      addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION)
      if (Build.VERSION.SDK_INT >= 26) {
        try {
          putExtra(
            DocumentsContract.EXTRA_INITIAL_URI,
            Uri.parse("content://com.android.externalstorage.documents/document/primary%3ADownload")
          )
        } catch (_: Exception) {
        }
      }
    }
    launchActivityForResult(pick) { result ->
      val uri = if (result?.resultCode == Activity.RESULT_OK) result.data?.data else null
      if (uri == null) {
        notifyJs("window.LanWarpAndroid && window.LanWarpAndroid.onFolderPicked('')")
        return@launchActivityForResult
      }
      val path = AndroidStorage.treeUriToFilePath(uri)
      if (path != null) {
        try {
          File(path).mkdirs()
        } catch (_: Exception) {
        }
        AndroidStorage.saveLastDestDir(this, path)
        val quoted = JSONObject.quote(path)
        notifyJs("window.LanWarpAndroid && window.LanWarpAndroid.onFolderPicked($quoted)")
      } else {
        val msg = JSONObject.quote("Pick a folder on Internal Storage or SD card.")
        notifyJs("window.LanWarpAndroid && window.LanWarpAndroid.onFolderError($msg)")
      }
    }
  }

  private fun notifyJs(script: String) {
    runOnUiThread { webView?.evaluateJavascript(script, null) }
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
