package io.github.sairamg8.lanwarp

import android.webkit.JavascriptInterface

/** Methods exposed to the web UI as `window.LanWarpAndroidBridge`. */
class AndroidBridge(private val activity: MainActivity) {
  @JavascriptInterface
  fun startKeepAlive(label: String) = TransferService.start(activity, label)

  @JavascriptInterface
  fun stopKeepAlive() = TransferService.stop(activity)

  @JavascriptInterface
  fun defaultDir(): String = activity.defaultDir()

  @JavascriptInterface
  fun consumeSharedPath(): String = activity.consumeSharedPath() ?: ""

  @JavascriptInterface
  fun consumeSharedPathsJson(): String = activity.consumeSharedPathsJson()

  @JavascriptInterface
  fun hasAllFilesAccess(): Boolean = activity.hasAllFilesAccess()

  @JavascriptInterface
  fun requestAllFilesAccess() = activity.runOnUiThread { activity.requestAllFilesAccess() }

  @JavascriptInterface
  fun storageRootsJson(): String = activity.storageRootsJson()

  @JavascriptInterface
  fun hasLocalNetworkAccess(): Boolean = activity.hasLocalNetworkAccess()

  @JavascriptInterface
  fun requestLocalNetworkAccess() = activity.runOnUiThread { activity.requestLocalNetworkAccess() }

  @JavascriptInterface
  fun lanBroadcastAddrsJson(): String = activity.lanBroadcastAddrsJson()

  @JavascriptInterface
  fun pickFiles() = activity.runOnUiThread { activity.pickFiles() }

  @JavascriptInterface
  fun pickFolder() = activity.runOnUiThread { activity.pickFolder() }
}
