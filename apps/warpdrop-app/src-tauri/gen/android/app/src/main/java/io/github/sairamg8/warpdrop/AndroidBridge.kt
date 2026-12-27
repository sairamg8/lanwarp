package io.github.sairamg8.warpdrop

import android.webkit.JavascriptInterface

/** Methods exposed to the web UI as `window.WarpDropAndroidBridge`. */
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
  fun pickFiles() = activity.runOnUiThread { activity.pickFiles() }
}
