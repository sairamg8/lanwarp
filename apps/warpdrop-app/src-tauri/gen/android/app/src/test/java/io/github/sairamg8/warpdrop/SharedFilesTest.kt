package io.github.sairamg8.warpdrop

import org.junit.Assert.assertEquals
import org.junit.Test

class SharedFilesTest {
  @Test
  fun sanitizeNameStripsPathsAndForbiddenCharacters() {
    assertEquals("report.pdf", SharedFiles.sanitizeName("dir/sub/report.pdf"))
    assertEquals("a_b_c_d_e_f_g_h", SharedFiles.sanitizeName("a\\b:c*d?e\"f<g>h|".dropLast(1)))
    assertEquals("a_b_c_d_e_f_g_h_", SharedFiles.sanitizeName("a\\b:c*d?e\"f<g>h|"))
  }

  @Test
  fun sanitizeNameFallsBackWhenBlankOrNull() {
    assertEquals("shared-file", SharedFiles.sanitizeName(null))
    assertEquals("shared-file", SharedFiles.sanitizeName(""))
    assertEquals("shared-file", SharedFiles.sanitizeName("   "))
    assertEquals("shared-file", SharedFiles.sanitizeName("folder/"))
  }

  @Test
  fun uniqueNameAppendsIncrementingPrefixOnCollision() {
    val used = mutableSetOf<String>()
    assertEquals("photo.jpg", SharedFiles.uniqueName("photo.jpg", used))
    assertEquals("2-photo.jpg", SharedFiles.uniqueName("photo.jpg", used))
    assertEquals("3-photo.jpg", SharedFiles.uniqueName("photo.jpg", used))
    assertEquals("video.mp4", SharedFiles.uniqueName("video.mp4", used))
  }
}
