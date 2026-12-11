<script setup>
// The id of a parameter where a view lists it, a noise parameter of the open problem marked
// (`core/noise.js`): a badge, and below the id the kind of its error model and its group where
// the extension of sbmlsim gives them.
import { computed, inject } from "vue";

import { ROLES } from "../core/noise.js";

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

const hint = computed(() => {
  const info = noise.value;
  if (!info) return undefined;
  const n = info.observables.length;
  let text = `A parameter of the noise of ${n === 1 ? "one observable" : `${n} observables`}`;
  if (info.role) text += `: the ${ROLES[info.role] ?? info.role}`;
  if (info.kind) text += ` of a ${info.kind} error model`;
  if (info.group) text += `, error group ${info.group}`;
  return text;
});
</script>

<template>
  <span class="parameter-id">
    <span class="name">
      <span class="mono"><template v-for="(part, k) in parts" :key="k"><wbr v-if="k > 0" />{{ part }}</template></span>
      <span v-if="noise" class="badge noise" :title="hint">noise</span>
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

.badge.noise {
  margin-left: 0.35rem;
  padding: 0 0.4rem;
  font-family: var(--font);
  font-size: 0.7rem;
  line-height: 1.35;
  vertical-align: 0.05em;
  background: var(--accent-soft);
  color: var(--accent);
}

.noise-detail {
  display: block;
  margin-top: 0.1rem;
  font-size: 0.75rem;
  color: var(--muted);
}
</style>
