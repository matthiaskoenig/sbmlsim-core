<script setup>
// The id of a parameter where a view lists it, a noise parameter of the open problem marked
// (`core/noise.js`): a badge, and below the id the kind of its error model and its group where
// the extension of sbmlsim gives them.
import { computed, inject } from "vue";

import { noiseHint } from "../core/noise.js";

const props = defineProps({
  id: { type: String, required: true },
  /** Whether the kind and the group go below the id; the badge says them in its title anyway. */
  detail: { type: Boolean, default: true },
});

const { state } = inject("store");

/** The id in parts, a line may break after a double underscore (`sigma_s__` and its group). */
const parts = computed(() => props.id.split(/(?<=__)/));

const noise = computed(() => state.problem?.noise?.get(props.id) ?? null);

const details = computed(() => {
  const info = noise.value;
  if (!info) return null;
  return [info.kind, info.group].filter(Boolean).join(" · ") || null;
});

const hint = computed(() => (noise.value ? noiseHint(noise.value) : undefined));
</script>

<template>
  <span class="parameter-id">
    <span class="name">
      <span class="mono"><template v-for="(part, k) in parts" :key="k"><wbr v-if="k > 0" />{{ part }}</template></span>
      <span v-if="noise" class="badge accent small noise" :title="hint">noise</span>
    </span>
    <span v-if="detail && details" class="noise-detail">{{ details }}</span>
  </span>
</template>

<style scoped>
.parameter-id {
  display: block;
}

.name .mono {
  overflow-wrap: break-word;
}

.noise {
  margin-left: 0.35rem;
  vertical-align: 0.05em;
}

.noise-detail {
  display: block;
  margin-top: 0.1rem;
  font-size: 0.75rem;
  color: var(--muted);
}
</style>
