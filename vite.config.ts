import { defineConfig, type Plugin } from "vite";
import react from "@vitejs/plugin-react";

const host = process.env.TAURI_DEV_HOST;

/**
 * Inline the entire classic ES2015 IIFE JS & CSS directly into production `dist/index.html`!
 * Eliminates blank blue screens on legacy Android 8/9 EMUI System WebView builds (e.g. Huawei FLA-AL20
 * `com.huawei.webview` Chromium 60-74) where `<script type="module" crossorigin>` OR external subresource
 * fetches to `http://tauri.localhost/assets/*.js` fail or stall silently! (v0.45.0 Item #6)
 */
function classicInlineWebViewPlugin(): Plugin {
  return {
    name: "cineecatch-classic-inline-webview-html",
    apply: "build",
    enforce: "post",
    transformIndexHtml: {
      order: "post",
      handler(html, ctx) {
        const bundle = ctx.bundle;
        if (!bundle) return html;

        let next = html;

        // 1. Inline any external CSS asset referenced in HTML
        next = next.replace(
          /<link\s+rel="stylesheet"\s+(?:crossorigin\s+)?href="([^"]+)"\s*\/?>\s*/gi,
          (full, href: string) => {
            const cleanKey = href.replace(/^\.?\//, "");
            const asset = bundle[cleanKey];
            if (asset && asset.type === "asset" && typeof asset.source === "string") {
              delete bundle[cleanKey];
              const safeCss = asset.source.replace(/<\/style/gi, "<\\/style");
              return `<style>${safeCss}</style>\n`;
            }
            return full.replace(/\s*crossorigin/gi, "");
          }
        );

        // 2. Inline the classic IIFE JS bundle directly before </body> (zero external JS fetch!)
        let inlineScript = "";
        next = next.replace(
          /<script\s+type="module"\s+(?:crossorigin\s+)?src="([^"]+)"\s*><\/script>\s*/gi,
          (_m, src: string) => {
            const cleanKey = src.replace(/^\.?\//, "");
            const chunk = bundle[cleanKey];
            if (chunk && chunk.type === "chunk") {
              delete bundle[cleanKey];
              const safeJs = chunk.code.replace(/<\/script/gi, "<\\/script");
              inlineScript = `<script>\n${safeJs}\n</script>`;
            } else {
              inlineScript = `<script defer src="${src}"></script>`;
            }
            return "";
          }
        );

        if (inlineScript) {
          next = next.replace("</body>", `${inlineScript}\n  </body>`);
        }
        return next;
      },
    },
  };
}

export default defineConfig(async () => ({
  plugins: [react(), classicInlineWebViewPlugin()],
  clearScreen: false,
  build: {
    // Classic ES2015 IIFE bundle inlined directly in index.html — works on Android 7-9 Huawei FLA-AL20 & macOS 10.15!
    target: ["es2015", "chrome58", "safari12"],
    cssTarget: ["chrome58", "safari12"],
    cssCodeSplit: false,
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
