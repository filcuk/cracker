// Tauri doesn't have a Node.js server to do proper SSR
// so we use adapter-static with a fallback to index.html to put the site in SPA mode
// See: https://svelte.dev/docs/kit/single-page-apps
// See: https://v2.tauri.app/start/frontend/sveltekit/ for more info
import adapter from "@sveltejs/adapter-static";
import { vitePreprocess } from "@sveltejs/vite-plugin-svelte";

/** @type {import('@sveltejs/kit').Config} */
const config = {
  preprocess: vitePreprocess(),
  // Inject each component's CSS from its JS instead of serving it as a separate
  // virtual module. In dev those modules sometimes went stale (the webview asked
  // for a component's CSS that the restarted/reloaded dev server hadn't
  // compiled, and Vite served the raw .svelte source instead), leaving a
  // component unstyled. Styles are tiny here, so injecting costs nothing.
  vitePlugin: {
    emitCss: false,
  },
  kit: {
    adapter: adapter({
      fallback: "index.html",
    }),
  },
};

export default config;
