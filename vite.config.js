// Tauri doesn't have a Node.js server to do proper SSR
// so we use adapter-static with a fallback to index.html to put the site in SPA mode
// See: https://svelte.dev/docs/kit/single-page-apps
// See: https://v2.tauri.app/start/frontend/sveltekit/ for more info
import adapter from "@sveltejs/adapter-static";
import { vitePreprocess } from "@sveltejs/vite-plugin-svelte";
import { defineConfig } from "vite";
import { sveltekit } from "@sveltejs/kit/vite";
// @ts-expect-error type error without @types/node package
import process from "node:process";
const host = process.env.TAURI_DEV_HOST;

/**
 * Dev only: tell the webview never to cache responses. SvelteKit's dev pages
 * had no Cache-Control, so WebKitGTK could reuse a stale page (e.g. after a
 * SvelteKit upgrade) pointing at modules that no longer exist, or a stale
 * component. Production builds are bundled into the app and unaffected.
 * @returns {import("vite").Plugin}
 */
function noStoreInDev() {
  return {
    name: "cracker:no-store-in-dev",
    apply: "serve",
    configureServer(server) {
      server.middlewares.use((_req, res, next) => {
        res.setHeader("Cache-Control", "no-store");
        next();
      });
    },
  };
}

// https://vite.dev/config/
export default defineConfig(() => ({
  plugins: [
    noStoreInDev(),
    sveltekit({
      preprocess: vitePreprocess(),
      // Inject each component's CSS from its JS instead of serving it as a separate
      // virtual module. In dev those modules sometimes went stale (the webview asked
      // for a component's CSS that the restarted/reloaded dev server hadn't
      // compiled, and Vite served the raw .svelte source instead), leaving a
      // component unstyled. Styles are tiny here, so injecting costs nothing.
      emitCss: false,
      adapter: adapter({ fallback: "index.html" }),
    })
  ],

  // Vite options tailored for Tauri development and only applied in `tauri dev` or `tauri build`
  //
  // 1. prevent Vite from obscuring rust errors
  clearScreen: false,
  // 2. tauri expects a fixed port, fail if that port is not available
  server: {
    port: 1420,
    strictPort: true,
    host: host || "127.0.0.1",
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
