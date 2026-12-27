package io.github.sairamg8.lanwarp

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class AndroidStorageTest {
  private val extAuth = "com.android.externalstorage.documents"
  private val dlAuth = "com.android.providers.downloads.documents"

  @Test
  fun resolvesPrimaryAndHomeFolders() {
    assertEquals(
      "/storage/emulated/0/Download",
      AndroidStorage.resolveDocumentTreePath(extAuth, "primary:Download")
    )
    assertEquals(
      "/storage/emulated/0/Movies/LanWarp",
      AndroidStorage.resolveDocumentTreePath(extAuth, "primary:Movies/LanWarp")
    )
    assertEquals(
      "/storage/emulated/0",
      AndroidStorage.resolveDocumentTreePath(extAuth, "primary:")
    )
    assertEquals(
      "/storage/emulated/0/Documents/Work",
      AndroidStorage.resolveDocumentTreePath(extAuth, "home:Work")
    )
  }

  @Test
  fun resolvesSdCardAndDownloadsProvider() {
    assertEquals(
      "/storage/1A2B-3C4D/Movies",
      AndroidStorage.resolveDocumentTreePath(extAuth, "1A2B-3C4D:Movies")
    )
    assertEquals(
      "/storage/emulated/0/Download",
      AndroidStorage.resolveDocumentTreePath(dlAuth, "downloads")
    )
    assertEquals(
      "/storage/emulated/0/Download/Test",
      AndroidStorage.resolveDocumentTreePath(dlAuth, "raw:/storage/emulated/0/Download/Test")
    )
  }

  @Test
  fun rejectsTraversalAndUnsupportedAuthorities() {
    assertNull(AndroidStorage.resolveDocumentTreePath(extAuth, "primary:Download/../secret"))
    assertNull(AndroidStorage.resolveDocumentTreePath(dlAuth, "raw:/storage/emulated/0/../etc"))
    assertNull(AndroidStorage.resolveDocumentTreePath("com.google.android.apps.docs.storage", "doc:1"))
  }
}
