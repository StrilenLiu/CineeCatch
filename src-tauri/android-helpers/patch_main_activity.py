#!/usr/bin/env python3
"""
Patch Tauri v2 Android MainActivity.kt to:
1. Apply safe native WindowInsets padding across Android 7 through Android 16 (status bar, cutout,
   3-button/gesture nav bar, IME) without crashing on Huawei EMUI 8/9 (API 26-28) devices (v0.45.0 Item #6).
2. Handle incoming Android Share / "Open With" intents (ACTION_SEND, ACTION_SEND_MULTIPLE, ACTION_VIEW)
   in both onCreate & onNewIntent, streaming content:// URIs into `cacheDir/cineecatch_shared_inbox/`
   with real display filenames so Android Gallery / Files -> Share to CineeCatch / CineeDrop works 100%
   even under Android 13+ Scoped Storage (v0.45.0 Item #7)!
"""
import glob
import os
import re
import sys


def main() -> int:
    candidates = glob.glob(
        os.path.join("src-tauri", "gen", "android", "app", "src", "main", "java", "**", "MainActivity.kt"),
        recursive=True,
    )
    if not candidates:
        print("patch_main_activity: MainActivity.kt not found", file=sys.stderr)
        return 1

    path = candidates[0]
    orig = open(path, "r", encoding="utf-8").read()
    m = re.search(r"^\s*package\s+([a-zA-Z0-9_.]+)", orig, re.MULTILINE)
    pkg = m.group(1) if m else "com.strilen.cineecatch"

    patched = f"""package {pkg}

import android.content.Intent
import android.content.res.Configuration
import android.graphics.Color
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Parcelable
import android.provider.OpenableColumns
import android.view.View
import android.webkit.MimeTypeMap
import android.webkit.WebView
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import java.io.File
import java.io.FileOutputStream

class MainActivity : TauriActivity() {{
  override fun onCreate(savedInstanceState: Bundle?) {{
    super.onCreate(savedInstanceState)

    try {{
      WebView.setWebContentsDebuggingEnabled(true)
    }} catch (_: Throwable) {{}}

    try {{
      val isNight = (resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK) == Configuration.UI_MODE_NIGHT_YES
      val barBgColor = if (isNight) Color.parseColor("#0B101B") else Color.parseColor("#F4F7FC")
      window.decorView.setBackgroundColor(barBgColor)

      val insetsCtrl = WindowCompat.getInsetsController(window, window.decorView)
      insetsCtrl.isAppearanceLightStatusBars = !isNight
      insetsCtrl.isAppearanceLightNavigationBars = !isNight

      val contentRoot: View? = findViewById(android.R.id.content)
      contentRoot?.let {{ root ->
        root.setBackgroundColor(barBgColor)
        ViewCompat.setOnApplyWindowInsetsListener(root) {{ v, insets ->
          try {{
            val bars = insets.getInsets(
              WindowInsetsCompat.Type.systemBars()
                or WindowInsetsCompat.Type.displayCutout()
                or WindowInsetsCompat.Type.ime()
            )
            v.setPadding(bars.left, bars.top, bars.right, bars.bottom)
          }} catch (_: Throwable) {{}}
          WindowInsetsCompat.CONSUMED
        }}
        ViewCompat.requestApplyInsets(root)
      }}
    }} catch (_: Throwable) {{}}

    handleIncomingShareIntent(intent)
  }}

  override fun onNewIntent(intent: Intent) {{
    super.onNewIntent(intent)
    setIntent(intent)
    handleIncomingShareIntent(intent)
  }}

  @Suppress("DEPRECATION")
  private fun extractSharedUris(intent: Intent?): List<Uri> {{
    if (intent == null) return emptyList()
    val action = intent.action ?: return emptyList()
    val result = LinkedHashSet<Uri>()

    when (action) {{
      Intent.ACTION_SEND -> {{
        val u: Uri? = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {{
          intent.getParcelableExtra(Intent.EXTRA_STREAM, Uri::class.java)
        }} else {{
          intent.getParcelableExtra<Parcelable>(Intent.EXTRA_STREAM) as? Uri
        }}
        if (u != null) result.add(u)
      }}
      Intent.ACTION_SEND_MULTIPLE -> {{
        val list: ArrayList<Uri>? = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {{
          intent.getParcelableArrayListExtra(Intent.EXTRA_STREAM, Uri::class.java)
        }} else {{
          intent.getParcelableArrayListExtra(Intent.EXTRA_STREAM)
        }}
        list?.forEach {{ result.add(it) }}
      }}
      Intent.ACTION_VIEW -> {{
        intent.data?.let {{ result.add(it) }}
      }}
    }}

    intent.clipData?.let {{ clip ->
      for (i in 0 until clip.itemCount) {{
        clip.getItemAt(i)?.uri?.let {{ result.add(it) }}
      }}
    }}

    return result.toList()
  }}

  private fun queryDisplayName(uri: Uri, idx: Int): String {{
    var name: String? = null
    try {{
      contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use {{ c ->
        if (c.moveToFirst()) {{
          val col = c.getColumnIndex(OpenableColumns.DISPLAY_NAME)
          if (col >= 0) name = c.getString(col)
        }}
      }}
    }} catch (_: Throwable) {{}}

    if (name.isNullOrBlank()) {{
      val seg = uri.lastPathSegment
      if (!seg.isNullOrBlank()) {{
        name = seg.substringAfterLast('/').substringAfterLast(':')
      }}
    }}

    var safe = (name ?: "shared_${{System.currentTimeMillis()}}_${{idx}}")
      .replace(Regex("[\\\\/:*?\\"<>|]"), "_")
      .trim()
    if (safe.isEmpty()) safe = "shared_${{System.currentTimeMillis()}}_${{idx}}"

    if (!safe.contains('.')) {{
      val mime = try {{ contentResolver.getType(uri) }} catch (_: Throwable) {{ null }}
      val ext = mime?.let {{ MimeTypeMap.getSingleton().getExtensionFromMimeType(it) }}
      if (!ext.isNullOrBlank()) {{
        safe = "$safe.$ext"
      }}
    }}
    return safe
  }}

  private fun handleIncomingShareIntent(intent: Intent?) {{
    val uris = extractSharedUris(intent)
    if (uris.isEmpty()) return

    Thread {{
      try {{
        val inboxDir = File(cacheDir, "cineecatch_shared_inbox")
        if (!inboxDir.exists()) inboxDir.mkdirs()

        val usedNames = HashSet<String>()
        for ((idx, uri) in uris.withIndex()) {{
          try {{
            var fname = queryDisplayName(uri, idx)
            if (!usedNames.add(fname.lowercase())) {{
              val dot = fname.lastIndexOf('.')
              fname = if (dot > 0) {{
                "${{fname.substring(0, dot)}}_${{idx + 1}}${{fname.substring(dot)}}"
              }} else {{
                "${{fname}}_${{idx + 1}}"
              }}
              usedNames.add(fname.lowercase())
            }}
            val tmpDest = File(inboxDir, ".tmp_${{System.nanoTime()}}_$fname")
            val finalDest = File(inboxDir, fname)
            contentResolver.openInputStream(uri)?.use {{ input ->
              FileOutputStream(tmpDest).use {{ output ->
                val buf = ByteArray(128 * 1024)
                while (true) {{
                  val n = input.read(buf)
                  if (n <= 0) break
                  output.write(buf, 0, n)
                }}
                output.flush()
              }}
            }}
            if (tmpDest.exists() && tmpDest.length() > 0L) {{
              if (finalDest.exists()) finalDest.delete()
              if (!tmpDest.renameTo(finalDest)) {{
                tmpDest.copyTo(finalDest, overwrite = true)
                tmpDest.delete()
              }}
            }} else {{
              tmpDest.delete()
            }}
          }} catch (_: Throwable) {{}}
        }}
      }} catch (_: Throwable) {{}}
    }}.start()
  }}
}}
"""
    with open(path, "w", encoding="utf-8", newline="\n") as f:
        f.write(patched)
    print(f"patch_main_activity: patched {path} (package={pkg})")
    return 0


if __name__ == "__main__":
    sys.exit(main())
