<script setup>
// The tables of the problem and the model, linked: an id in a cell goes to the row which defines
// it, an id in its defining cell to the rows which use it, with a history to go back and forth.
// The search of the page keeps the rows which match it in every table, with their count on its
// tab, and marks its words in the cells.
import { computed, inject, ref, watch } from "vue";

import { KIND_NAMES, resolve, TABLES } from "../core/links.js";
import { noiseHint } from "../core/noise.js";
import DataTable from "./DataTable.vue";
import Icon from "./Icon.vue";

const props = defineProps({
  /** The lowered words of the search, none for no search. */
  words: { type: Array, default: () => [] },
  /** The rows of every table which match the search, by table; `null` for no search. */
  found: { type: Object, default: null },
});
const emit = defineEmits(["navigate"]);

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

const searching = computed(() => props.found !== null);

const tabs = computed(() =>
  TABLES.map((table) => {
    const count = index.value.tables[table]?.rows.length ?? 0;
    return { table, label: LABELS[table], count, matches: props.found?.[table]?.length ?? count };
  }).filter(({ table, count }) => count > 0 || table === "measurements" || table === "parameters" || table === "observables"),
);

// a place of the explorer: a table with the rows to mark, or the uses of an id
const history = ref([{ kind: "table", table: "measurements", rows: [] }]);
const at = ref(0);
const place = computed(() => history.value[at.value]);

function go(next) {
  history.value = [...history.value.slice(0, at.value + 1), next];
  at.value = history.value.length - 1;
}

function openTable(table) {
  if (place.value.kind === "table" && place.value.table === table && place.value.rows.length === 0) return;
  go({ kind: "table", table, rows: [] });
}

/** Follows a link, which leaves the search: the rows it goes to are shown whether they match or not. */
function follow(target) {
  const found = resolve(index.value, target);
  emit("navigate");
  if (target.view === "uses") go({ kind: "uses", title: found.title, id: target.id, kindName: KIND_NAMES[target.kind], groups: found.groups });
  else go({ kind: "table", table: found.table, rows: found.rows, title: found.title });
}

function move(by) {
  at.value = Math.min(history.value.length - 1, Math.max(0, at.value + by));
}

// a search which no row of the table shown matches shows the first table which has a match
watch(
  () => props.found,
  (found) => {
    if (!found || place.value.kind !== "table" || place.value.rows.length > 0) return;
    if ((found[place.value.table]?.length ?? 0) > 0) return;
    const next = tabs.value.find(({ table }) => (found[table]?.length ?? 0) > 0);
    if (next) openTable(next.table);
  },
);

/** The rows of a table to show: the given ones (all for none), of them the ones of the search. */
function rowsOf(table, rows) {
  const found = props.found?.[table];
  if (!found) return rows;
  if (!rows) return found;
  const kept = new Set(found);
  return rows.filter((k) => kept.has(k));
}

/** The rows of every group of the uses of an id which the search keeps. */
const groupRows = computed(() => (place.value.kind === "uses" ? place.value.groups.map((group) => rowsOf(group.table, group.rows)) : []));

const emptyText = computed(() =>
  searching.value ? `No row of this table matches “${props.words.join(" ")}”.` : "The table has no rows.",
);

/** The badge of a noise parameter where its id is defined, in the parameter table. */
const markNoise = computed(() => {
  const noise = state.problem.noise;
  if (!noise || noise.size === 0) return null;
  return (column, value) => {
    const info = column === "parameterId" ? noise.get(value) : null;
    if (!info) return null;
    // the kind and the group of an error model of sbmlsim, as the views of the parameters say them
    const detail = [info.kind, info.group].filter(Boolean).join(" · ") || null;
    return { label: "noise", title: noiseHint(info), detail };
  };
});

/** The badges of the cells of a table: the noise parameters of the parameter table. */
const mark = (table) => (table === "parameters" ? markNoise.value : null);

const activeTable = computed(() => (place.value.kind === "table" ? place.value.table : null));
</script>

<template>
  <section class="explorer" aria-label="Tables">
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
          :class="{ none: searching && tab.matches === 0 }" :aria-pressed="activeTable === tab.table"
          :title="searching ? `${tab.matches} of ${tab.count} rows match` : `${tab.count} rows`" @click="openTable(tab.table)">
          {{ tab.label }}<span class="count">{{ searching ? `${tab.matches}/${tab.count}` : tab.count }}</span>
        </button>
      </div>
      <p class="legend card-note">
        <span><a class="sample definition">id</a> goes to its definition</span>
        <span><a class="sample uses">id</a> lists its uses</span>
      </p>
    </div>

    <template v-if="place.kind === 'table'">
      <div v-if="place.title" class="place">
        <Icon name="link" />
        <span>{{ place.title }}</span>
        <span v-if="place.rows.length === 0" class="badge warn">not defined in the tables</span>
        <span v-else class="badge">{{ place.rows.length === 1 ? `row ${place.rows[0] + 1}` : `${place.rows.length} rows` }}</span>
        <button class="button small quiet" type="button" @click="openTable(place.table)">Clear</button>
      </div>
      <DataTable :key="place.table" :index="index" :table="place.table" :rows="rowsOf(place.table, null)" :highlight="place.rows"
        :words="words" :empty="emptyText" :mark="mark(place.table)" @follow="follow" />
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
      <div v-for="(group, g) in place.groups" :key="group.table" class="group">
        <h3>
          <button class="group-link" type="button" @click="openTable(group.table)">{{ LABELS[group.table] }}</button>
          <span class="count">{{ group.rows.length }}</span>
        </h3>
        <DataTable :index="index" :table="group.table" :rows="groupRows[g]" :words="words" :empty="emptyText"
          :compact="place.groups.length > 1" :mark="mark(group.table)" @follow="follow" />
      </div>
    </template>
  </section>
</template>

<style scoped>
/* one column no wider than the page: a wide table scrolls inside its frame */
.explorer {
  display: grid;
  grid-template-columns: minmax(0, 1fr);
  gap: 0.75rem;
  min-width: 0;
}

.toolbar {
  display: flex;
  align-items: center;
  gap: 0.5rem 0.75rem;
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
  border: 1px solid var(--border-strong);
  border-radius: var(--radius-small);
  background: var(--raised);
  color: var(--muted);
  font-weight: 500;
  font-size: 0.88rem;
  cursor: pointer;
}

.table-tab:hover {
  color: var(--text);
  border-color: var(--text);
}

.table-tab.none {
  opacity: 0.55;
}

/* the table shown: ink with canvas text */
.table-tab[aria-pressed="true"] {
  border-color: var(--strong);
  background: var(--strong);
  color: var(--strong-text);
  opacity: 1;
}

.count {
  font-size: 0.75rem;
  font-variant-numeric: tabular-nums;
  opacity: 0.75;
}

.legend {
  display: flex;
  gap: 1rem;
  margin: 0;
  flex-wrap: wrap;
  font-size: 0.8rem;
}

/* the ids of the legend, drawn as the links of the tables (DataTable.vue) */
.sample {
  font-family: var(--mono);
  color: var(--link);
  text-decoration: underline dotted var(--accent);
  text-underline-offset: 0.2em;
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
  background: var(--selected);
  box-shadow: inset 2px 0 0 var(--accent);
  font-weight: 500;
  overflow-wrap: anywhere;
}

.place .icon {
  color: var(--muted);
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
  color: var(--link);
  font-weight: 600;
  text-decoration: underline;
  text-decoration-color: var(--accent);
  text-underline-offset: 0.2em;
  cursor: pointer;
}

.group-link:hover {
  text-decoration-thickness: 2px;
}

@media (max-width: 760px) {
  .legend {
    display: none;
  }

  /* the tabs of the tables scroll in one row beside the history */
  .table-tabs {
    flex-wrap: nowrap;
    overflow-x: auto;
    scrollbar-width: none;
  }

  .table-tab {
    flex: none;
  }
}
</style>
