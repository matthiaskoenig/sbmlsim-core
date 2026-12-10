<script setup>
// A `figure/1` spec drawn by plot.wasm into the page, interactive (`attachFigure`), at the width
// of its container so its text keeps its size: a new spec updates the figure in place.
import { onBeforeUnmount, onMounted, ref, toRaw, watch } from "vue";

import { loadHost, loadRenderer } from "../runtime.js";

const props = defineProps({
  spec: { type: Object, default: null },
  height: { type: Number, default: 300 },
  label: { type: String, default: "figure" },
});

const container = ref(null);
const failure = ref(null);
const loading = ref(true);
let handle = null;
let width = 0;
let observer = null;
let frame = 0;

function sized(spec) {
  // a plain object: the figure clones what it draws, which a reactive proxy is not
  return { ...toRaw(spec), width: Math.max(280, Math.round(width)), height: props.height };
}

async function draw() {
  if (!props.spec || !container.value || width === 0) return;
  try {
    const [core, plot] = await Promise.all([loadHost(), loadRenderer()]);
    if (!container.value || !props.spec) return;
    const spec = sized(props.spec);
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
    const next = entry.contentRect.width;
    if (Math.abs(next - width) < 1) return;
    width = next;
    schedule();
  });
  observer.observe(container.value);
});

watch(() => props.spec, schedule);

onBeforeUnmount(() => {
  cancelAnimationFrame(frame);
  observer?.disconnect();
  handle?.dispose();
  handle = null;
});
</script>

<template>
  <div class="figure-frame" :style="{ minHeight: `${height}px` }">
    <div ref="container" class="figure" role="img" :aria-label="label"></div>
    <div v-if="failure" class="figure-state error">The figure could not be drawn: {{ failure }}</div>
    <div v-else-if="loading && spec" class="figure-state"><span class="spinner"></span>Drawing</div>
  </div>
</template>

<style scoped>
.figure-frame {
  position: relative;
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
