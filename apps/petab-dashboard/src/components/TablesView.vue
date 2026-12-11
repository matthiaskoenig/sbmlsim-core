<script setup>
// The tables of the problem and the model, linked: an id in a cell goes to the row which defines
// it, an id in its defining cell to the rows which use it, with a history to go back and forth.
import { computed, inject, ref } from "vue";

import { KIND_NAMES, resolve, TABLES } from "../core/links.js";
import { noiseHint } from "../core/noise.js";
import DataTable from "./DataTable.vue";
import Icon from "./Icon.vue";

const { state } = inject("store");
const index = computed(() => state.problem.index);

const LABELS = {
  measurements: "Measurements",
  observables: "Observables",
  parameters: "Parameters",
  experiments: "Experiments",
  conditions: "Conditions",
  mappings: "Mappings",
  model: "Model",
};

const tabs = computed(() =>
  TABLES.map((table) => ({ table, label: LABELS[table], count: index.value.tables[table]?.rows.length ?? 0 })).filter(
    ({ table, count }) => count > 0 || table === "measurements" || table === "parameters" || table === "observables",
  ),
);

// a place of the explorer: a table with the rows to mark, or the uses of an id
const history = ref([{ kind: "table", table: "measurements", rows: [] }]);
const at = ref(0);
const place = computed(() => history.value[at.value]);
const filter = ref("");

function go(next) {
  history.value = [...history.value.slice(0, at.value + 1), next];
  at.value = history.value.length - 1;
}

function openTable(table) {
  if (place.value.kind === "table" && place.value.table === table && place.value.rows.length === 0) return;
  filter.value = "";
  go({ kind: "table", table, rows: [] });
}

function follow(target) {
  const found = resolve(index.value, target);
  filter.value = "";
  if (target.view === "uses") go({ kind: "uses", title: found.title, id: target.id, kindName: KIND_NAMES[target.kind], groups: found.groups });
  else go({ kind: "table", table: found.table, rows: found.rows, title: found.title });
}

function move(by) {
  at.value = Math.min(history.value.length - 1, Math.max(0, at.value + by));
  filter.value = "";
}

/** The badge of a noise parameter where its id is defined, in the parameter table. */
const markNoise = computed(() => {
  const noise = state.problem.noise;
  if (!noise || noise.size === 0) return null;
  return (column, value) => {
    const info = column === "parameterId" ? noise.get(value) : null;
    return info ? { label: "noise", title: noiseHint(info) } : null;
  };
});

/** The badges of the cells of a table: the noise parameters of the parameter table. */
const mark = (table) => (table === "parameters" ? markNoise.value : null);

const activeTable = computed(() => (place.value.kind === "table" ? place.value.table : null));
</script>

<template>
  <section class="explorer">
    <div class="toolbar">
      <div class="history">
        <button class="button small quiet" type="button" :disabled="at === 0" aria-label="Back" title="Back" @click="move(-1)">
          <Icon name="back" />
        </button>
        <button class="button small quiet" type="button" :disabled="at === history.length - 1" aria-label="Forward" title="Forward"
          @click="move(1)">
          <Icon name="forward" />
        </button>
      </div>
      <div class="table-tabs" role="group" aria-label="Tables">
        <button v-for="tab in tabs" :key="tab.table" type="button" class="table-tab"
          :aria-pressed="activeTable === tab.table" @click="openTable(tab.table)">
          {{ tab.label }}<span class="count">{{ tab.count }}</span>
        </button>
      </div>
      <label class="search">
        <Icon name="search" />
        <input v-model="filter" class="input" type="search" placeholder="Filter rows" aria-label="Filter rows" />
      </label>
    </div>

    <p class="legend card-note">
      <span><a class="sample definition">id</a> goes to its definition</span>
      <span><a class="sample uses">id</a> lists where it is used</span>
    </p>

    <template v-if="place.kind === 'table'">
      <div v-if="place.title" class="place">
        <Icon name="link" />
        <span>{{ place.title }}</span>
        <span v-if="place.rows.length === 0" class="badge warn">not defined in the tables</span>
        <span v-else class="badge">{{ place.rows.length === 1 ? `row ${place.rows[0] + 1}` : `${place.rows.length} rows` }}</span>
        <button class="button small quiet" type="button" @click="openTable(place.table)">Clear</button>
      </div>
      <DataTable :key="place.table" :index="index" :table="place.table" :highlight="place.rows" :filter="filter" :mark="mark(place.table)"
        @follow="follow" />
      <p v-if="place.table === 'model'" class="card-note">The ids of the models which a table may name, read from their SBML.</p>
    </template>

    <template v-else>
      <div class="place">
        <Icon name="link" />
        <span>{{ place.title }}</span>
        <span class="badge">{{ place.groups.reduce((n, group) => n + group.rows.length, 0) }} rows</span>
      </div>
      <div v-if="place.groups.length === 0" class="card empty">
        <Icon name="search" />
        <strong>No table uses {{ place.id }}</strong>
        <span>The {{ place.kindName }} is defined but named nowhere else in the tables.</span>
      </div>
      <div v-for="group in place.groups" :key="group.table" class="group">
        <h3>
          <button class="group-link" type="button" @click="openTable(group.table)">{{ LABELS[group.table] }}</button>
          <span class="count">{{ group.rows.length }}</span>
        </h3>
        <DataTable :index="index" :table="group.table" :rows="group.rows" :filter="filter" :compact="place.groups.length > 1"
          :mark="mark(group.table)" @follow="follow" />
      </div>
    </template>
  </section>
</template>

<style scoped>
.explorer {
  display: grid;
  gap: 0.75rem;
  min-width: 0;
}

.toolbar {
  display: flex;
  align-items: center;
  gap: 0.75rem;
  flex-wrap: wrap;
}

.history {
  display: flex;
  gap: 0.1rem;
}

.table-tabs {
  display: flex;
  gap: 0.3rem;
  flex-wrap: wrap;
  flex: 1;
  min-width: 0;
}

.table-tab {
  display: inline-flex;
  align-items: center;
  gap: 0.4rem;
  padding: 0.3rem 0.75rem;
  border: 1px solid var(--border);
  border-radius: 999px;
  background: var(--raised);
  color: var(--muted);
  font-weight: 500;
  font-size: 0.88rem;
  cursor: pointer;
}

.table-tab:hover {
  color: var(--text);
  border-color: var(--border-strong);
}

.table-tab[aria-pressed="true"] {
  border-color: var(--accent);
  background: var(--accent);
  color: var(--accent-text);
}

.count {
  font-size: 0.75rem;
  font-variant-numeric: tabular-nums;
  opacity: 0.75;
}

.search {
  position: relative;
  display: flex;
  align-items: center;
  width: 15rem;
}

.search .icon {
  position: absolute;
  left: 0.6rem;
  color: var(--faint);
}

.search .input {
  padding-left: 2rem;
}

.legend {
  display: flex;
  gap: 1.25rem;
  margin: -0.25rem 0 0;
  flex-wrap: wrap;
}

.sample {
  font-family: var(--mono);
  color: var(--accent);
  text-decoration: underline dotted color-mix(in srgb, currentColor 55%, transparent);
  text-underline-offset: 3px;
}

.sample.uses {
  font-weight: 600;
  text-decoration-style: solid;
}

.place {
  display: flex;
  align-items: center;
  gap: 0.5rem;
  flex-wrap: wrap;
  padding: 0.5rem 0.75rem;
  border-radius: var(--radius-small);
  background: var(--accent-soft);
  font-weight: 500;
  overflow-wrap: anywhere;
}

.place .icon {
  color: var(--accent);
}

.place .button {
  margin-left: auto;
}

.group {
  display: grid;
  gap: 0.4rem;
}

.group h3 {
  display: flex;
  align-items: baseline;
  gap: 0.4rem;
  margin: 0.25rem 0 0;
  font-size: 0.9rem;
}

.group-link {
  padding: 0;
  border: 0;
  background: none;
  color: var(--accent);
  font-weight: 600;
  cursor: pointer;
}

.group-link:hover {
  text-decoration: underline;
}

@media (max-width: 760px) {
  .search {
    width: 100%;
    order: 3;
  }
}
</style>
