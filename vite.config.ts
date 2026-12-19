import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

// Aliases starting with "/" resolve from the project root, so no Node path helpers are needed.
export default defineConfig({
  plugins: [react(), tailwindcss()],
  resolve: {
    alias: [
      { find: "@contracts", replacement: "/contracts/tauri-ipc.ts" },
      { find: /^@fixtures\//, replacement: "/contracts/fixtures/" },
      { find: /^@design\//, replacement: "/design/" },
      { find: /^@\//, replacement: "/src/" },
    ],
  },
  clearScreen: false,
  server: {
    port: 5173,
    strictPort: true,
    // Screenshot containers (.claude/scripts/shots.sh) reach the preview through this host name.
    allowedHosts: ["host.docker.internal"],
    // The project sits on a Windows bind mount inside Docker: inotify events don't arrive.
    watch: { usePolling: true, interval: 300, ignored: ["**/target/**", "**/src-tauri/**", "**/crates/**"] },
  },
  build: {
    target: "es2023",
    outDir: "dist",
    emptyOutDir: true,
  },
});
