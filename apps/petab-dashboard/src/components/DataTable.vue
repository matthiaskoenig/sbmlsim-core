<script setup>
// A table of a problem: its rows (all, or the ones given) under a sticky header, sortable by a
// column, the ids in its cells links to their definition or their uses, and the words of a search
// marked where they are.
import { computed, nextTick, ref, watch } from "vue";

import { cellSegments } from "../core/links.js";
import { highlight } from "../core/search.js";

const props = defineProps({
  index: { type: Object, required: true },
  table: { type: String, required: true },
  rows: { type: Array, default: null },
  highlight: { type: Array, default: () => [] },
  /** The lowered words of a search, marked in the cells. */
  words: { type: Array, default: () => [] },
  /** The text where no row is to be shown. */
  empty: { type: String, default: "The table has no rows." },
  compact: { type: Boolean, default: false },
  /** The badge of a cell after its text, `{ label, title, detail }` or `null`, by its column and value. */
  mark: { type: Function, default: null },
});
const emit = defineEmits(["follow"]);

/** The rows drawn at first and added by "Show more", so a table of many rows stays quick. */
const PAGE = 300;

const data = computed(() => props.index.tables[props.table] ?? { columns: [], rows: [] });
const sort = ref(null);
const shown = ref(PAGE);
const scroller = ref(null);

const marked = computed(() => new Set(props.highlight));

const numeric = computed(() => {
  const numbers = {};
  for (const column of data.value.columns) {
    const values = data.value.rows.map((row) => row[column]).filter((value) => value !== "" && value !== undefined);
    numbers[column] = values.length > 0 && values.every((value) => Number.isFinite(Number(value)));
  }
  return numbers;
});

const visible = computed(() => {
  let indices = props.rows ?? data.value.rows.map((_, k) => k);
  if (sort.value) {
    const { column, descending } = sort.value;
    const value = (k) => data.value.rows[k][column] ?? "";
    const compare = numeric.value[column]
      ? (a, b) => Number(value(a) || Number.NEGATIVE_INFINITY) - Number(value(b) || Number.NEGATIVE_INFINITY)
      : (a, b) => String(value(a)).localeCompare(String(value(b)), undefined, { numeric: true });
    indices = [...indices].sort((a, b) => (descending ? compare(b, a) : compare(a, b)) || a - b);
  }
  return indices;
});

const page = computed(() => visible.value.slice(0, shown.value));

function toggleSort(column) {
  if (sort.value?.column !== column) sort.value = { column, descending: false };
  else if (!sort.value.descending) sort.value = { column, descending: true };
  else sort.value = null;
}

function ariaSort(column) {
  if (sort.value?.column !== column) return "none";
  return sort.value.descending ? "descending" : "ascending";
}

/** The badges of a cell: the one of `mark`, or none. */
function marks(column, value) {
  const badge = props.mark?.(column, value);
  return badge ? [badge] : [];
}

/** The pieces of a cell: its links, and in every piece the words of the search marked. */
function segments(column, value) {
  return cellSegments(props.index, props.table, column, value).map((piece) => ({ ...piece, parts: highlight(piece.text, props.words) }));
}

watch(
  () => [props.table, props.rows],
  () => (shown.value = PAGE),
);

/** Scrolls the first highlighted row into view, showing it where it is beyond the drawn rows. */
async function reveal() {
  const first = props.highlight[0];
  if (first === undefined) return;
  const at = visible.value.indexOf(first);
  if (at >= shown.value) shown.value = at + PAGE;
  await nextTick();
  const row = scroller.value?.querySelector(`tr[data-row="${first}"]`);
  row?.scrollIntoView({ block: "center", behavior: "smooth" });
}

watch(() => props.highlight, reveal, { immediate: true, flush: "post" });
</script>

<template>
  <div ref="scroller" class="data-table" :class="{ compact }">
    <table>
      <thead>
        <tr>
          <th class="row-number" scope="col" aria-label="Row">#</th>
          <th v-for="column in data.columns" :key="column" scope="col" :aria-sort="ariaSort(column)"
            :class="{ num: numeric[column] }">
            <button type="button" class="sort" @click="toggleSort(column)">
              <span>{{ column }}</span>
              <span class="sort-mark" aria-hidden="true">{{ ariaSort(column) === "ascending" ? "▲" : ariaSort(column) === "descending" ? "▼" : "" }}</span>
            </button>
          </th>
        </tr>
      </thead>
      <tbody>
        <tr v-for="k in page" :key="k" :data-row="k" :class="{ marked: marked.has(k) }">
          <td class="row-number">{{ k + 1 }}</td>
          <td v-for="column in data.columns" :key="column" :class="{ num: numeric[column] }">
            <template v-for="(piece, p) in segments(column, data.rows[k][column])" :key="p">
              <a v-if="piece.target" href="#" class="link" :class="piece.target.view"
                :title="piece.target.view === 'uses' ? `Where ${piece.text} is used` : `The definition of ${piece.text}`"
                @click.prevent="emit('follow', piece.target)"><template v-for="(part, q) in piece.parts" :key="q"><mark v-if="part.match">{{ part.text }}</mark><template v-else>{{ part.text }}</template></template></a>
              <template v-for="(part, q) in piece.parts" v-else :key="q"><mark v-if="part.match">{{ part.text }}</mark><template v-else>{{ part.text }}</template></template>
            </template>
            <template v-for="badge in marks(column, data.rows[k][column])" :key="badge.label">
              <span class="badge accent small cell-mark" :title="badge.title">{{ badge.label }}</span>
              <span v-if="badge.detail" class="cell-detail">{{ badge.detail }}</span>
            </template>
          </td>
        </tr>
      </tbody>
    </table>
    <div v-if="visible.length === 0" class="no-rows">{{ empty }}</div>
    <div v-else-if="visible.length > shown" class="more">
      <span>{{ shown }} of {{ visible.length }} rows</span>
      <button class="button small" type="button" @click="shown += PAGE * 3">Show more</button>
    </div>
  </div>
</template>

<style scoped>
.data-table {
  overflow: auto;
  max-height: max(20rem, calc(100vh - 13rem));
  border: 1px solid var(--border);
  border-radius: var(--radius-small);
  background: var(--raised);
}

.cell-mark {
  margin-left: 0.4rem;
}

.cell-detail {
  display: block;
  color: var(--muted);
  font-family: var(--font);
  font-size: 0.75rem;
}

.data-table.compact {
  max-height: 20rem;
}

table {
  width: 100%;
  border-collapse: separate;
  border-spacing: 0;
  font-size: 0.86rem;
}

th {
  position: sticky;
  top: 0;
  z-index: 1;
  padding: 0;
  background: var(--surface);
  border-bottom: 1px solid var(--border-strong);
  text-align: left;
  white-space: nowrap;
}

.sort {
  display: inline-flex;
  align-items: center;
  gap: 0.3rem;
  width: 100%;
  padding: 0.5rem 0.75rem;
  border: 0;
  background: none;
  font-weight: 600;
  font-size: 0.8rem;
  color: var(--muted);
  cursor: pointer;
  text-align: inherit;
}

th.num .sort {
  justify-content: flex-end;
}

.sort:hover {
  color: var(--text);
}

th[aria-sort="ascending"] .sort,
th[aria-sort="descending"] .sort {
  color: var(--text);
}

.sort-mark {
  font-size: 0.6rem;
  min-width: 0.6rem;
}

td {
  padding: 0.38rem 0.75rem;
  border-bottom: 1px solid var(--border);
  vertical-align: top;
  max-width: 26rem;
  overflow-wrap: break-word;
  font-family: var(--mono);
  font-size: 0.82rem;
}

td.num {
  font-variant-numeric: tabular-nums;
  white-space: nowrap;
}

tbody tr:hover td {
  background: var(--hover);
}

tr.marked td {
  background: var(--highlight);
}

tr.marked:hover td {
  background: var(--highlight);
}

.row-number {
  position: sticky;
  left: 0;
  width: 1%;
  white-space: nowrap;
  overflow-wrap: normal;
  padding: 0.38rem 0.6rem;
  background: var(--surface);
  color: var(--faint);
  font-family: var(--font);
  font-size: 0.75rem;
  text-align: right;
  border-right: 1px solid var(--border);
}

th.row-number {
  z-index: 2;
  padding: 0.5rem 0.6rem;
  font-weight: 600;
}

/* the sticky column stays opaque over the cells which scroll under it */
tbody tr:hover td.row-number {
  background: linear-gradient(var(--hover), var(--hover)), var(--surface);
}

tr.marked td.row-number,
tr.marked:hover td.row-number {
  background: linear-gradient(var(--highlight), var(--highlight)), var(--surface);
}

tr.marked td.row-number {
  color: var(--text);
  font-weight: 600;
}

/* an id which links: the link colour, underlined in vermilion, dotted to its definition and
   solid to its uses */
.link {
  color: var(--link);
  text-decoration: underline dotted var(--accent);
  text-underline-offset: 0.2em;
}

/* a word of the search in a link keeps the underline of the link */
.link mark {
  text-decoration: inherit;
}

.link.uses {
  font-weight: 600;
  text-decoration-style: solid;
}

.link:hover {
  text-decoration: underline solid var(--accent);
  text-decoration-thickness: 2px;
}

.no-rows,
.more {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 0.75rem;
  padding: 1rem;
  color: var(--muted);
}

.more {
  position: sticky;
  left: 0;
  border-top: 1px solid var(--border);
}
</style>
