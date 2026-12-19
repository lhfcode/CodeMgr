import { defineConfig } from "vite";
import vue from "@vitejs/plugin-vue";
import Components from "unplugin-vue-components/vite";
import { NaiveUiResolver } from "unplugin-vue-components/resolvers";
// @ts-expect-error type error without @types/node package
import process from "node:process";
import tauriConfig from "./src-tauri/tauri.conf.json" with { type: "json" };
const host = process.env.TAURI_DEV_HOST;
// devUrl is served by Vite, not Tauri's embedded-asset protocol. Use the same
// baseline on HTTP responses; only the dev server may connect to the HMR socket.
const hmrHost = new URL(`http://${host || "localhost"}`).hostname;
const devCsp = Object.entries(tauriConfig.app.security.csp).map(([name, sources]) =>
  name === "connect-src" ? `${name} ${sources} ws://${hmrHost}:${host ? 1421 : 1420}` : `${name} ${sources}`,
).join("; ");

// https://vite.dev/config/
export default defineConfig(() => ({
  plugins: [
    vue(),
    Components({ resolvers: [NaiveUiResolver()], dts: "src/components.d.ts" }),
  ],

  // Vite options tailored for Tauri development and only applied in `tauri dev` or `tauri build`
  //
  // 1. prevent Vite from obscuring rust errors
  clearScreen: false,
  // 2. tauri expects a fixed port, fail if that port is not available
  server: {
    port: 1420,
    headers: { "Content-Security-Policy": devCsp },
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
      // 3. tell Vite to ignore watching `src-tauri`
      ignored: ["**/src-tauri/**"],
    },
  },
}));
