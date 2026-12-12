import { readFileSync } from "node:fs";

import vue from "@vitejs/plugin-vue";
import { defineConfig } from "vite";

// The release of sbmlsim-core the dashboard is built with, shown in its footer: the version of
// the JavaScript package of this repository, whose runtime the dashboard serves.
const coreVersion = JSON.parse(readFileSync(new URL("../../js/package.json", import.meta.url), "utf8")).version;

// The app is served from a sub-path (the docs of GitHub Pages, `/sbmlsim-core/petab_app/`) and
// from any static server, so every URL of the build is relative to its page.
export default defineConfig({
  base: "./",
  plugins: [vue()],
  define: { __SBMLSIM_CORE_VERSION__: JSON.stringify(coreVersion) },
  worker: { format: "es" },
  build: {
    outDir: process.env.PETAB_DASHBOARD_OUT ?? "dist",
    emptyOutDir: true,
    target: "es2022",
  },
  test: {
    environment: "node",
    include: ["test/**/*.test.js"],
    testTimeout: 120000,
  },
});
