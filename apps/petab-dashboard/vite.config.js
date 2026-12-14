import { readFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

import vue from "@vitejs/plugin-vue";
import { defineConfig } from "vite";

// The release of sbmlsim-core the dashboard is built with, shown in its footer: the version of
// the JavaScript package of this repository, whose runtime the dashboard serves.
const coreVersion = JSON.parse(readFileSync(new URL("../../js/package.json", import.meta.url), "utf8")).version;

/** The root of the repository, whose docs/ hold the identity the dashboard wears. */
const ROOT = fileURLToPath(new URL("../..", import.meta.url));

/** The licences which go with the files of the identity the build ships: the OFL of the fonts
 * beside them and the licence note of the mark beside it. */
const LICENCES = {
  "assets/fonts/OFL-PublicSans.txt": "docs/stylesheets/fonts/OFL-PublicSans.txt",
  "assets/fonts/OFL-JetBrainsMono.txt": "docs/stylesheets/fonts/OFL-JetBrainsMono.txt",
  "assets/brand/LICENSE-NOTE.txt": "docs/images/brand/LICENSE-NOTE.txt",
};

/** Emits the licences of `LICENCES` into the build. */
function licences() {
  return {
    name: "petab-dashboard-licences",
    apply: "build",
    generateBundle() {
      for (const [fileName, source] of Object.entries(LICENCES)) {
        this.emitFile({ type: "asset", fileName, source: readFileSync(path.join(ROOT, source)) });
      }
    },
  };
}

// The app is served from a sub-path (the docs of GitHub Pages, `/sbmlsim-core/petab_app/`) and
// from any static server, so every URL of the build is relative to its page. The mark, the
// favicons and the fonts are the files of docs/ (docs/images/brand/, docs/stylesheets/fonts/),
// which the build copies as files of their own, never inlined as data URIs: the fonts into
// assets/fonts/ and the marks into assets/brand/, each with its licence.
export default defineConfig({
  base: "./",
  plugins: [vue(), licences()],
  define: { __SBMLSIM_CORE_VERSION__: JSON.stringify(coreVersion) },
  worker: { format: "es" },
  server: { fs: { allow: [ROOT] } },
  build: {
    outDir: process.env.PETAB_DASHBOARD_OUT ?? "dist",
    emptyOutDir: true,
    target: "es2022",
    assetsInlineLimit: 0,
    rolldownOptions: {
      output: {
        assetFileNames: ({ names }) => {
          const name = names?.[0] ?? "";
          if (name.endsWith(".woff2")) return "assets/fonts/[name]-[hash][extname]";
          if (/\.(svg|png|ico)$/.test(name)) return "assets/brand/[name]-[hash][extname]";
          return "assets/[name]-[hash][extname]";
        },
      },
    },
  },
  test: {
    environment: "node",
    include: ["test/**/*.test.js"],
    testTimeout: 120000,
  },
});
