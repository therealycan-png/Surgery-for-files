import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import { fileURLToPath } from "node:url";

// The shared doc-surgery lib lives outside this folder; make it use this
// app's copies of React and the Tauri API.
const local = (p: string) => fileURLToPath(new URL(`./node_modules/${p}`, import.meta.url));

// Everything is bundled locally: the app makes no network requests.
export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  server: { port: 5174, strictPort: true },
  build: { target: "es2022", outDir: "dist", sourcemap: false },
  resolve: {
    dedupe: ["react", "react-dom", "@tauri-apps/api"],
    alias: [
      { find: /^react$/, replacement: local("react") },
      { find: /^react\/(.*)$/, replacement: local("react/$1") },
      { find: /^@tauri-apps\/api\/(.*)$/, replacement: local("@tauri-apps/api/$1") },
      { find: /^@tauri-apps\/plugin-dialog$/, replacement: local("@tauri-apps/plugin-dialog") },
    ],
  },
});
