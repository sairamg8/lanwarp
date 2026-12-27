package io.github.sairamg8.warpdrop

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.provider.OpenableColumns
import java.io.File

/** Turns Share Sheet / document-picker content URIs into real paths the Rust engine can read. */
object SharedFiles {
  private const val ROOT = "shared"

  fun urisFromIntent(intent: Intent?): List<Uri> = when (intent?.action) {
    Intent.ACTION_SEND -> listOfNotNull(streamExtra(intent))
    Intent.ACTION_SEND_MULTIPLE -> streamListExtra(intent)
    else -> emptyList()
  }

  @Suppress("DEPRECATION")
  private fun streamExtra(intent: Intent): Uri? =
    if (Build.VERSION.SDK_INT >= 33) {
      intent.getParcelableExtra(Intent.EXTRA_STREAM, Uri::class.java)
    } else {
      intent.getParcelableExtra(Intent.EXTRA_STREAM)
    }

  @Suppress("DEPRECATION")
  private fun streamListExtra(intent: Intent): List<Uri> =
    (if (Build.VERSION.SDK_INT >= 33) {
      intent.getParcelableArrayListExtra(Intent.EXTRA_STREAM, Uri::class.java)
    } else {
      intent.getParcelableArrayListExtra<Uri>(Intent.EXTRA_STREAM)
    }) ?: emptyList()

  /** Removes copies left by earlier app launches. */
  fun clearOld(ctx: Context) {
    File(ctx.cacheDir, ROOT).deleteRecursively()
  }

  /**
   * Copies URIs into the app cache. One file returns its path;
   * several return a `WarpDrop-share` folder holding all of them.
   */
  fun importUris(ctx: Context, uris: List<Uri>): String? {
    val copied = importUrisList(ctx, uris)
    return when {
      copied.isEmpty() -> null
      copied.size == 1 -> copied[0]
      else -> File(copied[0]).parent
    }
  }

  /** Copies URIs into a timestamped cache batch and returns all resulting file paths. */
  fun importUrisList(ctx: Context, uris: List<Uri>): List<String> {
    if (uris.isEmpty()) return emptyList()
    val batch = File(ctx.cacheDir, "$ROOT/${System.currentTimeMillis()}/WarpDrop-share")
    batch.mkdirs()
    val used = HashSet<String>()
    val paths = ArrayList<String>(uris.size)
    for (uri in uris) {
      val dest = File(batch, uniqueName(displayName(ctx, uri), used))
      val input = ctx.contentResolver.openInputStream(uri) ?: continue
      input.use { src -> dest.outputStream().use { src.copyTo(it, 1 shl 20) } }
      paths.add(dest.absolutePath)
    }
    return paths
  }

  private fun displayName(ctx: Context, uri: Uri): String {
    var name: String? = null
    try {
      ctx.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
        ?.use { c -> if (c.moveToFirst() && !c.isNull(0)) name = c.getString(0) }
    } catch (_: Exception) {
    }
    return sanitizeName(name ?: uri.lastPathSegment)
  }

  internal fun sanitizeName(raw: String?): String {
    val clean = (raw ?: "").substringAfterLast('/').replace(Regex("[\\\\:*?\"<>|]"), "_").trim()
    return clean.ifEmpty { "shared-file" }
  }

  internal fun uniqueName(base: String, used: MutableSet<String>): String {
    if (used.add(base)) return base
    var i = 2
    while (!used.add("$i-$base")) i++
    return "$i-$base"
  }
}
