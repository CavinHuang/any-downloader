import react from "@vitejs/plugin-react";
import { resolve } from "node:path";
import { defineConfig } from "vite";

export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  server: { port: 5173, strictPort: true },
  build: {
    outDir: "dist",
    target: "chrome110",
    // 各窗口独立挂载，确认下载不依赖主界面的可见性。
    rollupOptions: {
      input: {
        main: resolve(__dirname, "index.html"),
        confirm: resolve(__dirname, "download-confirm.html"),
        progress: resolve(__dirname, "download-progress.html"),
        complete: resolve(__dirname, "download-complete.html"),
      },
    },
  },
});
