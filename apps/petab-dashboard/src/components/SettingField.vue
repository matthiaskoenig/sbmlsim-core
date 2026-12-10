<script setup>
// A field of the settings of the fit (`state.settings`) or of the analyses
// (`state.analysisSettings`, `scope` "analysis"): its label, its input with the default of the
// engine in grey as the placeholder of an empty field, and what is wrong with its value.
import { computed, inject } from "vue";

const props = defineProps({
  field: { type: String, required: true },
  label: { type: String, required: true },
  placeholder: { type: String, default: "" },
  // `whole` for a whole number, `decimal` for a number of any form (1e-8)
  kind: { type: String, default: "decimal" },
  min: { type: Number, default: undefined },
  disabled: { type: Boolean, default: false },
  hint: { type: String, default: undefined },
  required: { type: Boolean, default: false },
  scope: { type: String, default: "fit" },
});

const { state } = inject("store");
const keys = props.scope === "analysis" ? { values: "analysisSettings", errors: "analysisErrors" } : { values: "settings", errors: "errors" };
const values = computed(() => state[keys.values]);
const error = computed(() => state[keys.errors][props.field]);
const ids = { hint: `${props.scope}-${props.field}-hint`, error: `${props.scope}-${props.field}-error` };
const described = computed(() => [props.hint ? ids.hint : null, error.value ? ids.error : null].filter(Boolean).join(" ") || undefined);

function clear() {
  if (state[keys.errors][props.field]) {
    const { [props.field]: _, ...rest } = state[keys.errors];
    state[keys.errors] = rest;
  }
}
</script>

<template>
  <label class="field" :class="{ invalid: error }" :title="hint">
    <span>{{ label }}</span>
    <input v-if="kind === 'whole'" v-model="values[field]" type="number" :min="min" step="1" :placeholder="placeholder"
      :disabled="disabled" :required="required" :name="field" :aria-invalid="error ? 'true' : undefined" :aria-describedby="described"
      @input="clear" />
    <input v-else v-model="values[field]" type="text" inputmode="decimal" :placeholder="placeholder" :disabled="disabled"
      :required="required" :name="field" :aria-invalid="error ? 'true' : undefined" :aria-describedby="described" @input="clear" />
    <span v-if="hint" :id="ids.hint" class="sr-only">{{ hint }}</span>
    <span v-if="error" :id="ids.error" class="field-error">Must be {{ error }}.</span>
  </label>
</template>
