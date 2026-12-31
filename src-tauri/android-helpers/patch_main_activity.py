#!/usr/bin/env python3
"""
Patch Tauri v2 Android MainActivity.kt to apply real native WindowInsets padding
for status bar, display cutout (notch/punch-hole), bottom navigation bar (3-button / gesture),
and soft keyboard (IME), plus adaptive status/nav bar appearance for light & dark themes.
Works reliably across Android 7 through Android 16 (including Huawei/Xiaomi/OPPO/Vivo WebViews
where CSS env(safe-area-inset-*) reports 0px under targetSdk 35 edge-to-edge).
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

import android.content.res.Configuration
import android.graphics.Color
import android.os.Bundle
import android.view.View
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat

class MainActivity : TauriActivity() {{
  override fun onCreate(savedInstanceState: Bundle?) {{
    super.onCreate(savedInstanceState)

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
        val bars = insets.getInsets(
          WindowInsetsCompat.Type.systemBars()
            or WindowInsetsCompat.Type.displayCutout()
            or WindowInsetsCompat.Type.ime()
        )
        v.setPadding(bars.left, bars.top, bars.right, bars.bottom)
        WindowInsetsCompat.CONSUMED
      }}
      ViewCompat.requestApplyInsets(root)
    }}
  }}
}}
"""
    with open(path, "w", encoding="utf-8", newline="\n") as f:
        f.write(patched)
    print(f"patch_main_activity: patched {path} (package={pkg})")
    return 0


if __name__ == "__main__":
    sys.exit(main())
