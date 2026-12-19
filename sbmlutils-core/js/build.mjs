import { execFileSync } from "node:child_process";
import { copyFileSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { createSbmlUtils } from "./index.mjs";

const root = fileURLToPath(new URL("../", import.meta.url));
const target = "wasm32-unknown-unknown";
execFileSync("cargo", [
  "build", "--locked", "--offline", "--quiet", "-p", "sbmlutils-wasm",
  "--profile", "wasm", "--target", target,
], { cwd: root, stdio: "inherit" });

const bytes = readFileSync(resolve(root, process.env.CARGO_TARGET_DIR || "target",
  target, "wasm", "sbmlutils_wasm.wasm"));
await createSbmlUtils(bytes);
const runtime = new URL("./runtime/", import.meta.url);
copyFileSync(resolve(root, "LICENSE"), resolve(root, "js", "LICENSE"));
mkdirSync(runtime, { recursive: true });
writeFileSync(new URL("sbmlutils-core.wasm", runtime), bytes);
console.log(`Built sbmlutils-core.wasm (${bytes.length} bytes, no imports).`);
