import { defineConfig } from "vite";
import { svelte } from "@sveltejs/vite-plugin-svelte";
import { resolve } from "node:path";

const host = process.env.TAURI_DEV_HOST;

// 多页面：每个窗口一个入口，按需加载，互不拖累
export default defineConfig({
  plugins: [svelte()],
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    host: host || "127.0.0.1",
    hmr: host ? { protocol: "ws", host, port: 1421 } : undefined,
    watch: { ignored: ["**/src-tauri/**"] },
  },
  build: {
    target: "safari15",
    rolldownOptions: {
      input: {
        launcher: resolve(import.meta.dirname, "index.html"),
        settings: resolve(import.meta.dirname, "settings.html"),
        json: resolve(import.meta.dirname, "json.html"),
        diff: resolve(import.meta.dirname, "diff.html"),
        shot: resolve(import.meta.dirname, "shot.html"),
        pin: resolve(import.meta.dirname, "pin.html"),
        qr: resolve(import.meta.dirname, "qr.html"),
        toolbox: resolve(import.meta.dirname, "toolbox.html"),
        services: resolve(import.meta.dirname, "services.html"),
        unsign: resolve(import.meta.dirname, "unsign.html"),
        clips: resolve(import.meta.dirname, "clips.html"),
      },
    },
  },
});
