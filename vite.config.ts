import vm from "node:vm";
import { defineConfig, type Plugin } from "vite";
import react from "@vitejs/plugin-react";

const host = process.env.TAURI_DEV_HOST;

/**
 * Inline the entire classic ES2015 IIFE JS & CSS directly into production `dist/index.html`!
 * CRITICAL (v0.46.0):
 * 1. ALWAYS use a replacement callback `() => ...` in `String.prototype.replace` — NEVER pass raw
 *    minified JS as a replacement string (otherwise `$'`, `$&`, `$`` inside minified code splice
 *    `</body></html>` right into the middle of the JS and trigger `SyntaxError: Unexpected token '<'`!).
 * 2. Escape `</script` and `<!--` inside inline JS and validate the emitted script with `new vm.Script(...)`
 *    at build time so a syntactically broken `dist/index.html` can NEVER be shipped!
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
              const safeJs = chunk.code
                .replace(/<\/script/gi, "<\\/script")
                .replace(/<!--/g, "<\\!--");
              // Build-time syntax verification: throws immediately if inline JS is not valid JavaScript!
              new vm.Script(safeJs, { filename: "dist/index.html#inline-bundle.js" });
              inlineScript = `<script>\n${safeJs}\n</script>`;
            } else {
              inlineScript = `<script defer src="${src}"></script>`;
            }
            return "";
          }
        );

        if (inlineScript) {
          // MUST use function replacer so `$'`, `$&`, `$`` in minified JS are NEVER expanded!
          const bodyCloseIdx = next.lastIndexOf("</body>");
          if (bodyCloseIdx !== -1) {
            next =
              next.slice(0, bodyCloseIdx) +
              inlineScript +
              "\n  " +
              next.slice(bodyCloseIdx);
          } else {
            next += "\n" + inlineScript;
          }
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
