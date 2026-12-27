package io.github.sairamg8.lanwarp

import android.content.Context
import android.net.Uri
import android.os.Environment
import android.provider.DocumentsContract
import org.json.JSONArray
import org.json.JSONObject
import java.io.File

/** Manages public Downloads/LanWarp defaults, persisted destination, roots, and SAF tree paths. */
object AndroidStorage {
  private const val PREFS_NAME = "lanwarp_prefs"
  private const val KEY_LAST_DEST_DIR = "last_dest_dir"

  fun appFallbackDir(ctx: Context): File {
    val dir = ctx.getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS) ?: ctx.filesDir
    dir.mkdirs()
    return dir
  }

  fun publicDefaultDir(): File {
    val dir = File(
      Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS),
      "LanWarp"
    )
    dir.mkdirs()
    return dir
  }

  fun defaultDir(ctx: Context, hasAllFiles: Boolean): String {
    if (hasAllFiles) {
      val saved = ctx.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
        .getString(KEY_LAST_DEST_DIR, null)
        ?.trim()
      if (!saved.isNullOrEmpty()) {
        val dir = File(saved)
        if (dir.isDirectory) return dir.absolutePath
      }
      return publicDefaultDir().absolutePath
    }
    return appFallbackDir(ctx).absolutePath
  }

  fun saveLastDestDir(ctx: Context, path: String) {
    ctx.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
      .edit()
      .putString(KEY_LAST_DEST_DIR, path)
      .apply()
  }

  fun storageRootsJson(ctx: Context, hasAllFiles: Boolean): String {
    val arr = JSONArray()
    if (hasAllFiles) {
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
      arr.put(rootJson("downloads", "Downloads/LanWarp", publicDefaultDir().absolutePath))
    } else {
      arr.put(rootJson("downloads", "App Downloads", appFallbackDir(ctx).absolutePath))
    }
    return arr.toString()
  }

  fun treeUriToFilePath(uri: Uri): String? {
    val authority = uri.authority ?: return null
    val docId = try {
      DocumentsContract.getTreeDocumentId(uri)
    } catch (_: Exception) {
      return null
    } ?: return null
    return resolveDocumentTreePath(authority, docId)
  }

  internal fun resolveDocumentTreePath(authority: String, treeDocId: String): String? {
    return when (authority) {
      "com.android.externalstorage.documents" -> resolveExternalStorage(treeDocId)
      "com.android.providers.downloads.documents" -> resolveDownloadsDoc(treeDocId)
      else -> null
    }
  }

  private fun resolveExternalStorage(treeDocId: String): String? {
    val sep = treeDocId.indexOf(':')
    val volume = if (sep >= 0) treeDocId.substring(0, sep) else treeDocId
    val relRaw = if (sep >= 0) treeDocId.substring(sep + 1) else ""
    if (volume.isEmpty() || volume.contains('/') || volume.contains('\\') || volume.contains("..")) {
      return null
    }
    val rel = sanitizeRelPath(relRaw) ?: return null
    val base = when {
      volume.equals("primary", ignoreCase = true) -> "/storage/emulated/0"
      volume.equals("home", ignoreCase = true) -> "/storage/emulated/0/Documents"
      else -> "/storage/$volume"
    }
    return if (rel.isEmpty()) base else "$base/$rel"
  }

  private fun resolveDownloadsDoc(treeDocId: String): String? = when {
    treeDocId == "downloads" || treeDocId == "msd:downloads" -> "/storage/emulated/0/Download"
    treeDocId.startsWith("raw:") -> {
      val raw = treeDocId.removePrefix("raw:")
      if (!raw.startsWith("/storage/") || raw.contains('\\') || raw.contains('\u0000')) {
        null
      } else if (raw.split('/').any { it == ".." || it == "." }) {
        null
      } else {
        raw.trimEnd('/')
      }
    }
    else -> null
  }

  private fun sanitizeRelPath(raw: String): String? {
    if (raw.contains('\\') || raw.contains('\u0000')) return null
    val trimmed = raw.trim('/')
    if (trimmed.isEmpty()) return ""
    val parts = trimmed.split('/').filter { it.isNotEmpty() }
    if (parts.any { it == ".." || it == "." }) return null
    return parts.joinToString("/")
  }

  private fun rootJson(id: String, label: String, path: String) =
    JSONObject().put("id", id).put("label", label).put("path", path)
}
