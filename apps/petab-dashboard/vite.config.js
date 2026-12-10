import vue from "@vitejs/plugin-vue";
import { defineConfig } from "vite";

// The app is served from a sub-path (the docs of GitHub Pages, `/sbmlsim-core/petab_app/`) and
// from any static server, so every URL of the build is relative to its page.
export default defineConfig({
  base: "./",
  plugins: [vue()],
  worker: { format: "iife" },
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
