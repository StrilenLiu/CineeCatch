import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

const host = process.env.TAURI_DEV_HOST;

export default defineConfig(async () => ({
  plugins: [react()],
  clearScreen: false,
  build: {
    // Broaden WebView compatibility (older Android System WebView 64+ & legacy macOS Safari 13) so UI never stays blank blue! (v0.43.0 Item #2)
    target: ["es2015", "chrome64", "safari13"],
    cssTarget: ["chrome64", "safari13"],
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
