import { defineConfig, type Plugin } from "vite";
import react from "@vitejs/plugin-react";

const host = process.env.TAURI_DEV_HOST;

/**
 * Strip `type="module"` & `crossorigin` from production HTML and emit a classic `<script defer>` tag
 * paired with Rollup `format: "iife"` + `inlineDynamicImports: true`.
 * Eliminates blank blue screens on legacy Android System WebView builds (e.g. Huawei FLA-AL20 EMUI 8/9
 * WebView 60-74 where `<script type="module" crossorigin>` or dynamic `import()` fails on `http://tauri.localhost`!).
 * (v0.44.0 Item #6)
 */
function classicWebViewPlugin(): Plugin {
  return {
    name: "cineecatch-classic-webview-html",
    apply: "build",
    enforce: "post",
    transformIndexHtml(html) {
      let scriptTag = "";
      let next = html.replace(
        /<script\s+type="module"\s+(?:crossorigin\s+)?src="([^"]+)"\s*><\/script>\s*/gi,
        (_m, src: string) => {
          scriptTag = `<script defer src="${src}"></script>`;
          return "";
        }
      );
      next = next.replace(
        /<link\s+rel="stylesheet"\s+crossorigin\s+href="([^"]+)">/gi,
        '<link rel="stylesheet" href="$1">'
      );
      if (scriptTag) {
        next = next.replace("</body>", `    ${scriptTag}\n  </body>`);
      }
      return next;
    },
  };
}

export default defineConfig(async () => ({
  plugins: [react(), classicWebViewPlugin()],
  clearScreen: false,
  build: {
    // Classic ES2015 IIFE bundle compatible with Android 7-9 WebView (Huawei FLA-AL20) & macOS 10.15 Safari 13+!
    target: ["es2015", "chrome58", "safari12"],
    cssTarget: ["chrome58", "safari12"],
    modulePreload: false,
    rollupOptions: {
      output: {
        format: "iife",
        inlineDynamicImports: true,
      },
    },
  },
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      ignored: ["**/src-tauri/**"],
    },
  },
}));
