// The renderer in a JavaScript host: the bytes of the native renderer, the time of a redraw, the
// pointer in data units and the messages of a refused spec.

import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";
import test from "node:test";

import { Plot, PlotError, columnValues, loadPlot } from "../plot.mjs";
import { ROOT, growPast2GiB, runtimeDir } from "./helpers.mjs";

const SPECS = path.join(ROOT, "crates", "plot", "tests", "specs");
const GOLDEN = path.join(ROOT, "crates", "plot", "tests", "golden");
/** Timing assertions apply only with SBMLSIM_CORE_BENCH=1: a shared runner is too noisy for them. */
const BENCH = process.env.SBMLSIM_CORE_BENCH === "1";
const wasm = () => path.join(runtimeDir(), "plot.wasm");
const spec = (name) => JSON.parse(readFileSync(path.join(SPECS, `${name}.json`), "utf8"));

const SIMPLE = {
  contract: "figure/1",
  width: 300,
  height: 200,
  grid: { rows: 1, columns: 1 },
  plots: [
    {
      id: "p",
      row: 0,
      column: 0,
      x: { label: "t" },
      y: { label: "c" },
      elements: [{ id: "c", kind: "curve", x: [0, 1, 2], y: [1, 2, 4] }],
    },
  ],
};

test("same bytes as native", async () => {
  const plot = await loadPlot(wasm());
  const names = readdirSync(SPECS)
    .filter((name) => name.endsWith(".json"))
    .map((name) => name.slice(0, -5));
  assert.ok(names.length > 0);
  for (const name of names) {
    const expected = readFileSync(path.join(GOLDEN, `${name}.svg`), "utf8");
    assert.equal(plot.render(spec(name)), expected, name);
  }
});

test("a plot whose buffers lie above 2 GiB renders the same bytes", async () => {
  // a curve of 200000 points: a spec of megabytes, whose buffer the memory below 2 GiB has no
  // room for, so it and the SVG lie above 2^31, negative i32s of plot.wasm
  const n = 200_000;
  const x = Array.from({ length: n }, (_, i) => i / 1000);
  const big = structuredClone(SIMPLE);
  big.plots[0].elements = [{ id: "c", kind: "curve", x, y: x.map(Math.sin) }];
  const expected = (await loadPlot(wasm())).render(big);
  const plot = await loadPlot(wasm());
  assert.ok(growPast2GiB(plot._exports, 1 << 22) < 0, "a buffer of megabytes lies above 2^31");
  assert.equal(plot.render(big), expected);
  assert.equal(plot.render(SIMPLE), (await loadPlot(wasm())).render(SIMPLE));
  const figure = plot.prepare(big);
  assert.equal(figure.svg(), expected);
  figure.dispose();
  assert.equal(plot.broken, false);
});

test("a source is a path, bytes, an ArrayBuffer or a WebAssembly.Module", async () => {
  const bytes = readFileSync(wasm());
  const expected = (await loadPlot(wasm())).render(SIMPLE);
  assert.equal((await loadPlot(new Uint8Array(bytes))).render(SIMPLE), expected);
  const buffer = bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength);
  assert.equal((await loadPlot(buffer)).render(JSON.stringify(SIMPLE)), expected);
  // a module compiled once gives instances of their own
  const module = await WebAssembly.compile(bytes);
  const [a, b] = [await loadPlot(module), await loadPlot(module)];
  assert.equal(a.render(SIMPLE), expected);
  assert.equal(b.render(SIMPLE), expected);
  await assert.rejects(loadPlot(42), TypeError);
});

test("the geometry reports the size the figure is drawn at", async () => {
  const plot = await loadPlot(wasm());
  const [plot0] = SIMPLE.plots;
  const labelled = { ...plot0, elements: [{ ...plot0.elements[0], label: "concentration" }] };
  const outside = { ...SIMPLE, legend: { position: "outside" }, plots: [labelled] };
  const geometry = plot.geometry(outside);
  const width = Number(/<svg[^>]* width="([0-9.]+)"/.exec(plot.render(outside))[1]);
  assert.equal(geometry.width, width);
  assert.ok(geometry.width > SIMPLE.width, `${geometry.width}`);
  assert.equal(geometry.height, SIMPLE.height);
});

test("the room of the tick labels keeps the plot area whatever the labels", async () => {
  const plot = await loadPlot(wasm());
  // a frame of no ticks, of short labels and of labels of six and seven characters
  const frame = (ticks, labels, room) => {
    const axis = (label, min, max) => ({
      label,
      min,
      max,
      ticks,
      tick_labels: labels,
      ...(room === undefined ? {} : { tick_label_room: room }),
    });
    return {
      ...SIMPLE,
      plots: [{ ...SIMPLE.plots[0], legend: false, x: axis("t", -1, 1), y: axis("c", -1, 1), elements: [] }],
    };
  };
  const states = (room) => [
    frame([], [], room),
    frame([0], ["0"], room),
    frame([-0.5, 0, 0.5], ["-0.0025", "0", "0.0012"], room),
  ];
  const axisLines = (svg) => [...svg.matchAll(/charton-axis-line"><path d="([^"]*)"/g)].map((m) => m[1]);
  const kept = states(50);
  const lines = kept.map((s) => axisLines(plot.render(s)));
  assert.equal(lines[0].length, 2);
  assert.deepEqual(lines[1], lines[0]);
  assert.deepEqual(lines[2], lines[0]);
  const rects = kept.map((s) => plot.geometry(s).plots[0].rect);
  assert.deepEqual(rects[1], rects[0]);
  assert.deepEqual(rects[2], rects[0]);
  // without the room the labels decide the margins
  const free = states(undefined).map((s) => plot.geometry(s).plots[0].rect);
  assert.notDeepEqual(free[2], free[0]);
  // a negative room is refused with its path
  assert.throws(
    () => plot.render(frame([], [], -1)),
    (error) => error.name === "PlotError" && /plots\[0\]\.x\.tick_label_room/.test(error.message),
  );
});

test("render under 16 ms (asserted with SBMLSIM_CORE_BENCH=1)", async () => {
  const plot = await loadPlot(wasm());
  const figure = spec("benchmark");
  plot.render(figure);
  const times = [];
  for (let i = 0; i < 20; i += 1) {
    const start = performance.now();
    plot.render(figure);
    times.push(performance.now() - start);
  }
  times.sort((a, b) => a - b);
  const median = (times[9] + times[10]) / 2;
  const p95 = times[18];
  console.log(`# render median ${median.toFixed(2)} ms, p95 ${p95.toFixed(2)} ms`);
  if (BENCH) {
    assert.ok(median < 16, `median ${median} ms`);
    assert.ok(p95 < 16, `p95 ${p95} ms`);
  }
});

test("pick in data units", async () => {
  const plot = await loadPlot(wasm());
  const geometry = plot.geometry(SIMPLE);
  assert.ok(geometry.plots.length === 1);
  assert.equal(plot.pick(SIMPLE, -50, -50), null);
  // scan the panel for a pixel which picks the middle point
  let hit = null;
  for (let x = 0; x < 300 && !hit; x += 2) {
    for (let y = 0; y < 200 && !hit; y += 2) hit = plot.pick(SIMPLE, x, y, 3);
  }
  assert.ok(hit, "some pixel picks a point");
  assert.equal(hit.plot, "p");
  assert.equal(hit.element, "c");
  assert.ok([1, 2, 4].includes(hit.values.y) && [0, 1, 2].includes(hit.values.x), JSON.stringify(hit));
  assert.equal(hit.values.y, [1, 2, 4][hit.index]);
});

test("invalid spec throws with the path", async () => {
  const plot = await loadPlot(wasm());
  const bad = structuredClone(SIMPLE);
  bad.plots[0].elements[0].y = [1, 2];
  assert.throws(() => plot.render(bad), (error) => error.name === "PlotError" && /plots/.test(error.message));
  assert.throws(() => plot.render("{}"), /: /);
  // a refusal leaves the instance usable
  assert.ok(plot.render(SIMPLE).startsWith("<svg"));
});

test("a file URL is a path in Node", async () => {
  const url = pathToFileURL(wasm());
  const expected = (await loadPlot(wasm())).render(SIMPLE);
  assert.equal((await loadPlot(url)).render(SIMPLE), expected);
  assert.equal((await loadPlot(url.href)).render(SIMPLE), expected);
});

test("prepared figure equals the unprepared answers", async () => {
  const plot = await loadPlot(wasm());
  for (const name of readdirSync(SPECS).map((f) => f.slice(0, -5))) {
    const figure = plot.prepare(spec(name));
    assert.equal(figure.svg(), readFileSync(path.join(GOLDEN, `${name}.svg`), "utf8"), name);
    assert.deepEqual(figure.geometry(), plot.geometry(spec(name)), name);
    const panel = figure.geometry().plots[0].rect;
    const [x, y] = [panel.x + panel.width / 2, panel.y + panel.height / 2];
    assert.deepEqual(figure.pick(x, y, 30), plot.pick(spec(name), x, y, 30), name);
    figure.dispose();
  }
});

test("prepared figure picks without re-parsing (timing asserted with SBMLSIM_CORE_BENCH=1)", async () => {
  const plot = await loadPlot(wasm());
  const figure = plot.prepare(spec("benchmark"));
  const panel = figure.geometry().plots[0].rect;
  const [x, y] = [panel.x + panel.width / 2, panel.y + panel.height / 2];
  figure.pick(x, y);
  const times = [];
  for (let i = 0; i < 50; i += 1) {
    const start = performance.now();
    figure.pick(x + i, y, 8);
    times.push(performance.now() - start);
  }
  times.sort((a, b) => a - b);
  const median = times[25];
  console.log(`# prepared pick median ${median.toFixed(3)} ms`);
  if (BENCH) assert.ok(median < 0.5, `median ${median} ms`);
  figure.dispose();
});

test("a disposed figure throws and a refused spec is no handle", async () => {
  const plot = await loadPlot(wasm());
  const figure = plot.prepare(SIMPLE);
  figure.dispose();
  figure.dispose();
  assert.throws(() => figure.svg(), /disposed/);
  assert.throws(() => figure.pick(1, 1), /disposed/);
  assert.throws(() => plot.prepare("{}"), (error) => error.name === "PlotError");
  assert.ok(plot.render(SIMPLE).startsWith("<svg"));
});

test("a failure of any kind marks the plot broken", async () => {
  const memory = new WebAssembly.Memory({ initial: 1 });
  let freed = 0;
  const exports = {
    memory,
    allocate: () => 16,
    deallocate: () => {
      freed += 1;
    },
    render() {
      throw new Error("plot.wasm called WASI fd_write");
    },
    geometry: () => 1,
    pick: () => 1,
  };
  const plot = new Plot(exports, () => "panicked at src/x.rs:1");
  assert.throws(() => plot.render(SIMPLE), /fd_write.*panicked at src\/x\.rs:1.*unusable/s);
  assert.equal(plot.broken, true);
  assert.equal(freed, 0, "nothing is freed in an instance which failed");
  assert.throws(() => plot.geometry(SIMPLE), /unusable/);
  // a RangeError (stack overflow) and a failing allocate are failures as well
  for (const failing of [
    { ...exports, render() { throw new RangeError("Maximum call stack size exceeded"); } },
    { ...exports, allocate() { throw new Error("out of memory"); } },
  ]) {
    const other = new Plot(failing);
    assert.throws(() => other.render(SIMPLE), /unusable/);
    assert.equal(other.broken, true);
  }
});

test("buffers are freed when a spec is refused", async () => {
  const memory = new WebAssembly.Memory({ initial: 1 });
  const freed = [];
  const plot = new Plot({
    memory,
    allocate: (n) => (n === 8 ? 8 : 64),
    deallocate: (p, n) => freed.push([p, n]),
    render: () => 0,
  });
  assert.throws(() => plot.render(SIMPLE), PlotError);
  assert.equal(freed.length, 3, "the result, out and the input");
  assert.equal(plot.broken, false);
});

test("a trap makes the plot unusable", async () => {
  // a panic of the module is a `WebAssembly.RuntimeError` out of its export: the exports here
  // are a memory and a `render` which traps
  const memory = new WebAssembly.Memory({ initial: 1 });
  const plot = new Plot({
    memory,
    allocate: () => 16,
    deallocate() {},
    render() {
      throw new WebAssembly.RuntimeError("unreachable");
    },
    geometry: () => 1,
    pick: () => 1,
  });
  assert.throws(() => plot.render(SIMPLE), /failed \(unreachable\)/);
  assert.throws(() => plot.render(SIMPLE), /unusable/);
  assert.throws(() => plot.geometry(SIMPLE), /unusable/);
  // another Plot is not affected
  assert.ok((await loadPlot(wasm())).render(SIMPLE).startsWith("<svg"));
});

/** The bits of a double, as a hex text. */
const bits = (v) => {
  const view = new DataView(new ArrayBuffer(8));
  view.setFloat64(0, v, true);
  return view.getBigUint64(0, true).toString(16);
};

test("columnValues reads both forms of a column bit for bit", () => {
  const awkward = [0, -0, 5e-324, -5e-324, 2.225073858507201e-308, 1 / 3, -2 / 3, 0.1 + 0.2, Number.MAX_VALUE, -Number.MAX_VALUE];
  const view = new DataView(new ArrayBuffer((awkward.length + 3) * 8));
  awkward.forEach((v, i) => view.setFloat64(i * 8, v, true));
  // a gap: the quiet NaN of a writer, another NaN and an infinity
  view.setBigUint64(awkward.length * 8, 0x7ff8000000000000n, true);
  view.setBigUint64((awkward.length + 1) * 8, 0xfff8deadbeef0000n, true);
  view.setFloat64((awkward.length + 2) * 8, Infinity, true);
  const column = { f64: Buffer.from(view.buffer).toString("base64") };
  const values = columnValues(column);
  assert.ok(values instanceof Float64Array);
  assert.deepEqual([...values.slice(0, awkward.length)].map(bits), awkward.map(bits));
  assert.ok([...values.slice(awkward.length)].every(Number.isNaN));
  // an array, a gap null
  assert.deepEqual([...columnValues([1, null, -0])].map(bits), [1, NaN, -0].map(bits));
  assert.deepEqual(columnValues({ f64: "" }).length, 0);
  assert.throws(() => columnValues({ f64: "AAAAAAAAAA==" }), (e) => e instanceof PlotError && /7 bytes/.test(e.message));
  assert.throws(() => columnValues({ f64: "AA*A" }), PlotError);
  assert.throws(() => columnValues({ f32: "AAAAAAAAAAA=" }), PlotError);
  assert.throws(() => columnValues(3), PlotError);
});

test("a spec of encoded columns draws the bytes of its arrays", async () => {
  const plot = await loadPlot(wasm());
  const encoded = readFileSync(path.join(SPECS, "f64_columns.json"), "utf8");
  assert.match(encoded, /"f64"/);
  assert.equal(plot.render(encoded), plot.render(spec("every_kind")));
  assert.equal(plot.render(JSON.parse(encoded)), readFileSync(path.join(GOLDEN, "every_kind.svg"), "utf8"));
  const figure = plot.prepare(encoded);
  assert.deepEqual(figure.geometry(), plot.geometry(spec("every_kind")));
  figure.dispose();
  // a column which is no base64 of doubles is refused with its path
  const broken = JSON.parse(encoded);
  broken.plots[0].elements[0].y = { f64: "AAAAAAAAAA==" };
  assert.throws(() => plot.render(broken), (e) => e instanceof PlotError && /^plots\[0\]\.elements\[0\]: `f64` holds 7 bytes/.test(e.message));
});
