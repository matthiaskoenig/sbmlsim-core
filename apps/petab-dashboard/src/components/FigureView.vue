<script setup>
// A `figure/1` spec drawn by plot.wasm into the page, interactive (`attachFigure`), at the width
// of its container so its text keeps its size: a new spec updates the figure in place. A figure
// of a fixed `height` is drawn at that height; a plot of the report (`layout`) is laid out for
// its box (`core/layout.js`), built again for the width it is drawn at with its `build`, and an
// `expanded` one fills the height of its container too. The colours of its elements follow the
// theme of the page (`themed`).
import { onBeforeUnmount, onMounted, ref, toRaw, watch } from "vue";

import { sizeFigure, themed } from "../core/layout.js";
import { loadHost, loadRenderer } from "../runtime.js";
import { theme } from "../theme.js";

const props = defineProps({
  spec: { type: Object, default: null },
  build: { type: Function, default: null },
  height: { type: Number, default: 300 },
  layout: { type: Boolean, default: false },
  expanded: { type: Boolean, default: false },
  label: { type: String, default: "figure" },
});

const container = ref(null);
const failure = ref(null);
const loading = ref(true);
let handle = null;
let box = { width: 0, height: 0 };
let observer = null;
let frame = 0;

function sized(spec, plot) {
  // a plain object: the figure clones what it draws, which a reactive proxy is not
  const raw = themed(toRaw(spec), theme.value);
  const build = props.build && ((width) => themed(props.build(width), theme.value));
  if (props.layout) return sizeFigure(raw, { width: box.width, height: box.height, expanded: props.expanded }, plot, build);
  return { ...raw, width: Math.max(280, Math.round(box.width)), height: props.height };
}

async function draw() {
  if (!props.spec || !container.value || box.width === 0) return;
  try {
    const [core, plot] = await Promise.all([loadHost(), loadRenderer()]);
    if (!container.value || !props.spec) return;
    const spec = sized(props.spec, plot);
    if (handle) handle.update(spec);
    else handle = core.attachFigure(container.value, plot, spec, { select: false });
    failure.value = null;
  } catch (error) {
    failure.value = error.message;
  } finally {
    loading.value = false;
  }
}

function schedule() {
  cancelAnimationFrame(frame);
  frame = requestAnimationFrame(draw);
}

onMounted(() => {
  observer = new ResizeObserver(([entry]) => {
    const { width, height } = entry.contentRect;
    // the height of the container is the one of the figure but in the full window
    if (Math.abs(width - box.width) < 1 && (!props.expanded || Math.abs(height - box.height) < 1)) return;
    box = { width, height };
    schedule();
  });
  observer.observe(container.value);
});

watch([() => props.spec, theme], schedule);

onBeforeUnmount(() => {
  cancelAnimationFrame(frame);
  observer?.disconnect();
  handle?.dispose();
  handle = null;
});
</script>

<template>
  <div class="figure-frame" :class="{ expanded }" :style="expanded ? undefined : { minHeight: `${layout ? 200 : height}px` }">
    <div ref="container" class="figure" role="img" :aria-label="label"></div>
    <div v-if="failure" class="figure-state error">The figure could not be drawn: {{ failure }}</div>
    <div v-else-if="loading && spec" class="figure-state"><span class="spinner"></span>Drawing</div>
  </div>
</template>

<style scoped>
.figure-frame {
  position: relative;
}

.figure-frame.expanded,
.figure-frame.expanded .figure {
  height: 100%;
}

/* a figure of the full window which its panels keep from filling its height is in its middle */
.figure-frame.expanded .figure {
  display: flex;
  flex-direction: column;
  justify-content: center;
}

.figure-state {
  position: absolute;
  inset: 0;
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 0.5rem;
  color: var(--muted);
}

.figure-state.error {
  color: var(--danger);
  padding: 1rem;
  text-align: center;
}
</style>
