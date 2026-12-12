// Writes the runtime of the dashboard into `public/runtime/`, from the build of this repository:
//
//   npm run assets                          # builds the command line, takes its runtime
//   npm run assets -- --cli PATH            # the runtime of a command line built already
//   npm run assets -- --runtime DIR         # the runtime of `sbmlsim-core runtime -o DIR`
//   npm run assets -- --check               # the files are there and the inline build is current
//   npm run assets -- --benchmark-only      # the conversions of the benchmark collection only
//
// It also copies the problems of the PEtab benchmark collection which the collection has in PEtab
// v1 only, as sbmlsim converts them to PEtab v2 (`uv run scripts/petab_benchmark.py download` of
// the repository), into `public/benchmark/<id>/`, where the dashboard opens them; the problems the
// collection has in PEtab v2 it downloads from GitHub. They are read from `--benchmark DIR`,
// `$SBMLSIM_BENCHMARK_PATH` or the cache of sbmlsim at the commit of `benchmark/index.json`; without
// them the dashboard lists those problems and says that this build carries no conversions, and
// `--check` fails with `PETAB_DASHBOARD_REQUIRE_BENCHMARK=1`, which the build of the docs sets.
//
// The runtime is `engine.wasm`, `mathlib.wasm`, `compiler.wasm` and `plot.wasm` of
// `sbmlsim-core runtime` with their notices, and the inline build of the JavaScript host
// (`python/sbmlsim_core/web/sbmlsim-core.js`, `node js/build.mjs`). The files are generated and
// never committed: they are a function of the commit, which the docs workflow builds them from.

import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const APP = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const ROOT = path.resolve(APP, "..", "..");
const OUT = path.join(APP, "public", "runtime");
const INLINE = path.join(ROOT, "python", "sbmlsim_core", "web", "sbmlsim-core.js");

/** The files of `sbmlsim-core runtime -o` the dashboard serves, by their names there and here: the
 * notices as text, which the site of the docs would render as a page of its own. */
const RUNTIME = {
  "engine.wasm": "engine.wasm",
  "mathlib.wasm": "mathlib.wasm",
  "compiler.wasm": "compiler.wasm",
  "plot.wasm": "plot.wasm",
  "THIRD_PARTY.md": "THIRD_PARTY.txt",
};
const SERVED = Object.values(RUNTIME);
/** The name of the inline build in the runtime of the dashboard. */
const HOST = "sbmlsim-core.js";
/** The digests of the files, which `--check` compares. */
const DIGESTS = "VERSION.json";
/** The conversions of the problems of the benchmark collection the dashboard serves. */
const BENCHMARK_OUT = path.join(APP, "public", "benchmark");
const BENCHMARK = JSON.parse(readFileSync(path.join(APP, "benchmark", "index.json"), "utf8"));
/** The problems the dashboard opens from `public/benchmark/`, with the files it reads. */
const CONVERTED = BENCHMARK.problems.filter((entry) => entry.encoding === "converted");

function digest(file) {
  return createHash("sha256").update(readFileSync(file)).digest("hex");
}

function option(name) {
  const k = process.argv.indexOf(name);
  return k < 0 ? undefined : process.argv[k + 1];
}

function fail(message) {
  console.error(`assets: ${message}`);
  process.exit(1);
}

/** The command line of the repository: the one given, or a release build with the feature browser. */
function cli() {
  const given = option("--cli") ?? process.env.SBMLSIM_CORE_CLI;
  if (given) return given;
  execFileSync("cargo", ["build", "--release", "--quiet", "-p", "sbmlsim-cli", "--features", "browser"], {
    cwd: ROOT,
    stdio: "inherit",
  });
  const target = process.env.CARGO_TARGET_DIR ?? path.join(ROOT, "target");
  return path.join(target, "release", "sbmlsim-core");
}

/** The directory of the collection as sbmlsim downloads it, with the problems in PEtab v2 in `v2/`. */
function benchmarkDir() {
  const given = option("--benchmark") ?? process.env.SBMLSIM_BENCHMARK_PATH;
  if (given) return given;
  const cache = process.env.XDG_CACHE_HOME ?? path.join(homedir(), ".cache");
  return path.join(cache, "sbmlsim", "petab-benchmark", BENCHMARK.commit);
}

/** The files of the conversions which `public/benchmark/` lacks. */
function missingConversions(root) {
  return CONVERTED.flatMap(({ id, files }) => files.map(({ name }) => `${id}/${name}`)).filter((file) => !existsSync(path.join(root, file)));
}

function writeBenchmark() {
  const source = path.join(benchmarkDir(), "v2");
  rmSync(BENCHMARK_OUT, { recursive: true, force: true });
  const missing = missingConversions(source);
  if (missing.length > 0) {
    console.warn(
      `assets: ${source} lacks ${missing.length} files of the benchmark collection (${missing[0]}, ...): ` +
        "the dashboard lists its converted problems without opening them; run 'uv run scripts/petab_benchmark.py download' in the repository",
    );
    return;
  }
  for (const { id, files } of CONVERTED) {
    mkdirSync(path.join(BENCHMARK_OUT, id), { recursive: true });
    for (const { name } of files) copyFileSync(path.join(source, id, name), path.join(BENCHMARK_OUT, id, name));
  }
  console.log(`assets: wrote the conversions of ${CONVERTED.length} problems of the benchmark collection to public/benchmark`);
}

function check() {
  const missing = [...SERVED, HOST, DIGESTS].filter((name) => !existsSync(path.join(OUT, name)));
  if (missing.length > 0) fail(`public/runtime has no ${missing.join(", ")}: run 'npm run assets'`);
  const recorded = JSON.parse(readFileSync(path.join(OUT, DIGESTS), "utf8"));
  for (const name of [...SERVED, HOST]) {
    if (recorded[name] !== digest(path.join(OUT, name))) fail(`public/runtime/${name} was changed: run 'npm run assets'`);
  }
  if (recorded[HOST] !== digest(INLINE)) {
    fail(`public/runtime/${HOST} is not the inline build of the sources: run 'npm run assets'`);
  }
  console.log("assets: public/runtime is the runtime of the build and the current inline build");
  const conversions = missingConversions(BENCHMARK_OUT);
  if (conversions.length > 0 && process.env.PETAB_DASHBOARD_REQUIRE_BENCHMARK === "1") {
    fail(`public/benchmark lacks ${conversions.length} files of the benchmark collection (${conversions[0]}, ...): run 'npm run assets'`);
  }
  if (conversions.length > 0) console.warn("assets: public/benchmark lacks the conversions of the benchmark collection");
}

function write() {
  let runtime = option("--runtime") ?? process.env.SBMLSIM_CORE_RUNTIME;
  let temporary = null;
  if (!runtime) {
    temporary = mkdtempSync(path.join(process.env.TMPDIR ?? tmpdir(), "petab-dashboard-"));
    execFileSync(cli(), ["runtime", "-o", temporary], { stdio: ["ignore", "ignore", "inherit"] });
    runtime = temporary;
  }
  if (path.resolve(runtime) === OUT) fail("the runtime to copy is public/runtime itself");
  try {
    const digests = {};
    rmSync(OUT, { recursive: true, force: true });
    mkdirSync(OUT, { recursive: true });
    for (const [name, served] of Object.entries(RUNTIME)) {
      const source = path.join(runtime, name);
      if (!existsSync(source)) fail(`${runtime} has no ${name}`);
      copyFileSync(source, path.join(OUT, served));
      digests[served] = digest(source);
    }
    copyFileSync(INLINE, path.join(OUT, HOST));
    digests[HOST] = digest(INLINE);
    writeFileSync(path.join(OUT, DIGESTS), `${JSON.stringify(digests, null, 2)}\n`);
    console.log(`assets: wrote ${[...SERVED, HOST].join(", ")} to public/runtime`);
  } finally {
    if (temporary) rmSync(temporary, { recursive: true, force: true });
  }
}

if (process.argv.includes("--check")) check();
else if (process.argv.includes("--benchmark-only")) writeBenchmark();
else {
  write();
  writeBenchmark();
}
