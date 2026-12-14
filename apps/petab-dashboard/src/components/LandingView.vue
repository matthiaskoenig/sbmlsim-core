<script setup>
// The page which opens a problem: the examples of the dashboard, the problems of the PEtab
// benchmark collection to browse and search, and the drop zone of the reader's own problem, as
// files, a folder or a zip.
import { computed, inject, ref } from "vue";

import { BENCHMARK, citationOf, COLLECTION, formatBytes, statusOf } from "../core/benchmark.js";
import { EXAMPLES } from "../core/examples.js";
import { highlight, matches, terms } from "../core/search.js";
import Icon from "./Icon.vue";

const store = inject("store");
const { state } = store;

const dragging = ref(false);
const filesInput = ref(null);
const folderInput = ref(null);

const opening = computed(() => state.busy === "opening");
const busy = computed(() => state.busy !== null);
/** The problem being opened, whose card shows a spinner. */
const pending = ref(null);

function referenceText(reference) {
  if (!reference) return null;
  return reference.kind === "optimum"
    ? `best known log-likelihood ${reference.llh}`
    : `log-likelihood ${reference.llh} at the nominal values`;
}

/** Whether a click on a link should open it in the page, not in a new tab or window. */
const inPage = (event) => !(event.ctrlKey || event.metaKey || event.shiftKey || event.altKey || event.button > 0);

async function openExample(event, id) {
  if (!inPage(event)) return;
  event.preventDefault();
  pending.value = `example:${id}`;
  try {
    await store.openExample(id);
  } finally {
    pending.value = null;
  }
}

async function openBenchmark(event, id) {
  if (!inPage(event)) return;
  event.preventDefault();
  pending.value = `benchmark:${id}`;
  try {
    await store.openBenchmark(id);
  } finally {
    pending.value = null;
  }
}

// the benchmark collection: its problems with what they are, searched and filtered by outcome
const entries = BENCHMARK.map((entry) => {
  const citation = citationOf(entry.id);
  const status = statusOf(entry);
  const size = (entry.files ?? []).reduce((n, file) => n + file.bytes, 0);
  return {
    entry,
    citation,
    status,
    size,
    text: [entry.id, citation.journal, citation.year, entry.description, status.label, ...(entry.references ?? [])].join(" ").toLowerCase(),
  };
});

const FILTERS = [
  { key: "all", label: "All" },
  { key: "pass", label: "Verified" },
  { key: "tolerance", label: "Differs" },
  { key: "other", label: "Not tested or unsupported" },
];
const filter = ref("all");
const filterCounts = computed(() => ({
  all: entries.length,
  pass: entries.filter(({ entry }) => entry.status === "pass").length,
  tolerance: entries.filter(({ entry }) => entry.status === "tolerance").length,
  other: entries.filter(({ entry }) => entry.status !== "pass" && entry.status !== "tolerance").length,
}));

const query = ref("");
const words = computed(() => terms(query.value));
const shown = computed(() =>
  entries.filter(({ entry, text }) => {
    if (filter.value === "pass" || filter.value === "tolerance") {
      if (entry.status !== filter.value) return false;
    } else if (filter.value === "other" && (entry.status === "pass" || entry.status === "tolerance")) return false;
    return matches(text, words.value);
  }),
);
const mark = (text) => highlight(text, words.value);

async function choose(event) {
  const files = [...event.target.files];
  event.target.value = "";
  if (files.length > 0) await store.openUpload(files);
}

/** The files of a dropped entry of the file system, a folder walked with the paths of its files. */
async function walk(entry, prefix = "") {
  if (entry.isFile) {
    const file = await new Promise((resolve, reject) => entry.file(resolve, reject));
    return [{ file, path: `${prefix}${file.name}` }];
  }
  const reader = entry.createReader();
  const children = [];
  for (;;) {
    const batch = await new Promise((resolve, reject) => reader.readEntries(resolve, reject));
    if (batch.length === 0) break;
    children.push(...batch);
  }
  const nested = await Promise.all(children.map((child) => walk(child, `${prefix}${entry.name}/`)));
  return nested.flat();
}

async function drop(event) {
  dragging.value = false;
  if (busy.value) return;
  const items = [...(event.dataTransfer?.items ?? [])];
  const dropped = items.map((item) => item.webkitGetAsEntry?.()).filter(Boolean);
  const chosen = dropped.length > 0 ? (await Promise.all(dropped.map((entry) => walk(entry)))).flat() : [...event.dataTransfer.files];
  if (chosen.length > 0) await store.openUpload(chosen);
}

function leave(event) {
  if (!event.currentTarget.contains(event.relatedTarget)) dragging.value = false;
}

const COMMIT_URL = `https://github.com/${COLLECTION.repository}/tree/${COLLECTION.commit}`;
</script>

<template>
  <div class="landing">
    <section class="intro">
      <div>
        <h1>Explore and fit a PEtab problem</h1>
        <p>
          Open an example, a problem of the PEtab benchmark collection or your own problem of PEtab v2. Its overview and its
          linked tables are one search away, and a fit runs the engine of sbmlsim-core on the workers of this page.
          The problems of the collection are downloaded from GitHub; your own files never leave your machine.
        </p>
      </div>
      <button v-if="state.problem && !opening" class="button" type="button" @click="state.view = 'problem'">
        <Icon name="back" />Back to {{ state.problem.title }}
      </button>
    </section>

    <section v-if="opening" class="card loading" aria-live="polite">
      <span class="spinner big"></span>
      <div>
        <p class="loading-title">Opening the problem</p>
        <p class="card-note">{{ state.stage || "Starting the engine" }}</p>
      </div>
    </section>

    <section aria-labelledby="examples-title">
      <h2 id="examples-title" class="section">Examples and your own problem</h2>
      <div class="examples">
        <article v-for="example in EXAMPLES" :key="example.id" class="card example"
          :class="{ current: state.problem?.example?.id === example.id }">
          <div class="example-body">
            <h3>
              <Icon name="flask" />
              <a :href="`?example=${example.id}`" class="title-link" @click="openExample($event, example.id)">{{ example.title }}</a>
            </h3>
            <p class="card-note">{{ example.citation }}</p>
            <p class="example-note">{{ example.note }}</p>
            <p v-if="example.reference" class="example-ref">{{ referenceText(example.reference) }}</p>
          </div>
          <div class="example-foot">
            <span v-if="pending === `example:${example.id}`" class="spinner" aria-label="opening"></span>
            <span v-else-if="state.problem?.example?.id === example.id" class="badge ok"><Icon name="check" />Open</span>
            <button v-else class="button small" type="button" :disabled="busy" @click="openExample($event, example.id)">Open</button>
          </div>
        </article>
        <div class="dropzone card" :class="{ dragging }" @dragover.prevent="dragging = true" @dragenter.prevent="dragging = true"
          @dragleave="leave" @drop.prevent="drop">
          <Icon name="upload" class="drop-icon" />
          <p class="drop-title">Your problem</p>
          <p class="card-note">Drop the YAML, tables, models and README of a problem of PEtab v2 here: files, a folder or a zip.</p>
          <div class="drop-actions">
            <button class="button small" type="button" :disabled="busy" @click="filesInput.click()"><Icon name="file" />Files or zip</button>
            <button class="button small" type="button" :disabled="busy" @click="folderInput.click()"><Icon name="folder" />Folder</button>
          </div>
          <p class="drop-private"><Icon name="check" />Opened on this machine, never uploaded</p>
          <input ref="filesInput" class="sr-only" type="file" name="files" multiple accept=".yaml,.yml,.tsv,.xml,.sbml,.zip,.md" tabindex="-1"
            aria-label="Files or zip of a PEtab problem" @change="choose" />
          <input ref="folderInput" class="sr-only" type="file" name="folder" webkitdirectory tabindex="-1" aria-label="Folder of a PEtab problem"
            @change="choose" />
        </div>
      </div>
    </section>

    <section class="benchmark" aria-labelledby="benchmark-title">
      <div class="benchmark-head">
        <div>
          <h2 id="benchmark-title" class="section">PEtab benchmark collection</h2>
          <p class="card-note benchmark-note">
            {{ entries.length }} problems of
            <a :href="COMMIT_URL" target="_blank" rel="noopener noreferrer">{{ COLLECTION.repository }}</a>
            at <code>{{ COLLECTION.commit.slice(0, 8) }}</code> ({{ COLLECTION.license }}), downloaded when opened. Their outcome is
            the one of the tests of sbmlsim-core against the simulations of the collection and the log-likelihoods of AMICI.
          </p>
        </div>
      </div>
      <div class="benchmark-tools">
        <label class="search">
          <Icon name="search" />
          <input v-model="query" class="input" type="search" placeholder="Search the collection" name="benchmark-search" aria-label="Search the benchmark collection"
            autocomplete="off" spellcheck="false" @keydown.esc="query = ''" />
        </label>
        <div class="filters" role="group" aria-label="Outcome">
          <button v-for="option in FILTERS" :key="option.key" type="button" class="filter" :aria-pressed="filter === option.key"
            @click="filter = option.key">
            {{ option.label }}<span class="count">{{ filterCounts[option.key] }}</span>
          </button>
        </div>
      </div>

      <div class="card problems">
        <div class="problem-row problem-header" aria-hidden="true">
          <span>Problem</span>
          <span class="num">Measurements</span>
          <span class="num">Estimated</span>
          <span class="num">Species</span>
          <span class="num">Reactions</span>
          <span>Outcome</span>
          <span></span>
        </div>
        <ul class="problem-list">
          <li v-for="{ entry, citation, status, size } in shown" :key="entry.id" class="problem-row"
            :class="{ current: state.problem?.benchmark?.id === entry.id }">
            <div class="problem-name">
              <a v-if="status.openable" :href="`?benchmark=${entry.id}`" class="title-link mono" @click="openBenchmark($event, entry.id)">
                <template v-for="(part, q) in mark(entry.id)" :key="q"><mark v-if="part.match">{{ part.text }}</mark><template v-else>{{ part.text }}</template></template>
              </a>
              <span v-else class="mono">{{ entry.id }}</span>
              <span class="citation">{{ citation.journal }} {{ citation.year }}</span>
              <p class="description">
                <template v-for="(part, q) in mark(entry.description)" :key="q"><mark v-if="part.match">{{ part.text }}</mark><template v-else>{{ part.text }}</template></template>
              </p>
            </div>
            <span class="num" data-label="Measurements">{{ entry.counts ? entry.counts.measurements.toLocaleString("en") : "-" }}</span>
            <span class="num" data-label="Estimated">{{ entry.counts ? entry.counts.estimated.toLocaleString("en") : "-" }}</span>
            <span class="num" data-label="Species">{{ entry.model.species.toLocaleString("en") }}</span>
            <span class="num" data-label="Reactions">{{ entry.model.reactions.toLocaleString("en") }}</span>
            <span class="outcome">
              <span class="badge" :class="status.tone" :title="status.reason ? `${status.text} ${status.reason}` : status.text">{{ status.label }}</span>
              <span v-if="entry.encoding === 'converted'" class="encoding" title="The collection has it in PEtab v1; sbmlsim converts it to PEtab v2">converted</span>
            </span>
            <span class="row-action">
              <span v-if="pending === `benchmark:${entry.id}`" class="spinner" aria-label="opening"></span>
              <span v-else-if="state.problem?.benchmark?.id === entry.id" class="badge ok"><Icon name="check" />Open</span>
              <button v-else-if="status.openable" class="button small" type="button" :disabled="busy" :title="`Download ${formatBytes(size)} and open`"
                @click="openBenchmark($event, entry.id)">Open</button>
              <span v-else class="unavailable" :title="status.reason ?? status.text">Not available</span>
            </span>
          </li>
        </ul>
        <div v-if="shown.length === 0" class="no-problems">No problem of the collection matches “{{ query }}”.</div>
      </div>
    </section>
  </div>
</template>

<style scoped>
.landing {
  display: grid;
  grid-template-columns: minmax(0, 1fr);
  gap: 1.5rem;
  min-width: 0;
}

.intro {
  display: flex;
  justify-content: space-between;
  align-items: flex-start;
  gap: 1rem;
}

.intro h1 {
  margin: 0;
  font-size: 1.45rem;
  font-weight: 650;
  letter-spacing: -0.01em;
}

.intro p {
  max-width: 52rem;
  margin: 0.4rem 0 0;
  color: var(--muted);
}

.intro .button {
  flex: none;
  max-width: 22rem;
  overflow: hidden;
  text-overflow: ellipsis;
}

.loading {
  display: flex;
  align-items: center;
  gap: 1rem;
  padding: 1.25rem 1.5rem;
}

.loading-title {
  margin: 0;
  font-weight: 600;
}

.loading .card-note {
  margin: 0;
}

.spinner.big {
  width: 1.6rem;
  height: 1.6rem;
  border-width: 3px;
}

/* the seven examples and the drop zone of the reader's problem: four by two on a wide page */
.examples {
  display: grid;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  gap: 0.75rem;
}

.example {
  display: flex;
  flex-direction: column;
  justify-content: space-between;
  gap: 0.6rem;
  padding: 0.9rem 1rem;
  transition: border-color 0.12s;
}

.example:hover {
  border-color: var(--border-strong);
}

/* the example which is open: the tint of the current item in a vermilion frame */
.example.current {
  border-color: var(--accent);
  background: linear-gradient(var(--selected), var(--selected)), var(--raised);
}

.example h3 {
  display: flex;
  align-items: center;
  gap: 0.45rem;
  margin: 0;
  font-size: 0.95rem;
  font-weight: 600;
  overflow-wrap: anywhere;
}

.example h3 .icon {
  color: var(--muted);
}

.title-link {
  color: inherit;
  text-decoration: none;
}

.title-link:hover {
  color: var(--link);
  text-decoration: underline;
  text-decoration-color: var(--accent);
  text-underline-offset: 0.2em;
}

.example .card-note {
  margin: 0.2rem 0 0;
  font-size: 0.8rem;
}

.example-note {
  margin: 0.45rem 0 0;
  font-size: 0.86rem;
}

.example-ref {
  margin: 0.35rem 0 0;
  font-size: 0.78rem;
  color: var(--faint);
}

.example-foot {
  display: flex;
  justify-content: flex-end;
  align-items: center;
  min-height: 2rem;
}

.dropzone {
  display: grid;
  justify-items: center;
  align-content: center;
  gap: 0.35rem;
  padding: 1.25rem 1rem;
  border: 2px dashed var(--border-strong);
  box-shadow: none;
  text-align: center;
  transition: border-color 0.12s, background 0.12s;
}

.dropzone.dragging {
  border-color: var(--accent);
  background: linear-gradient(var(--selected), var(--selected)), var(--raised);
}

.drop-icon {
  width: 2rem;
  height: 2rem;
  color: var(--muted);
}

.drop-title {
  margin: 0.2rem 0 0;
  font-weight: 600;
}

.dropzone .card-note {
  margin: 0;
  max-width: 20rem;
}

.drop-actions {
  display: flex;
  gap: 0.5rem;
  margin-top: 0.6rem;
  flex-wrap: wrap;
  justify-content: center;
}

.drop-private {
  display: inline-flex;
  align-items: center;
  gap: 0.35rem;
  margin: 0.6rem 0 0;
  color: var(--ok);
  font-size: 0.8rem;
}

.benchmark {
  display: grid;
  gap: 0.75rem;
  min-width: 0;
}

.benchmark-head .section {
  margin-bottom: 0.3rem;
}

.benchmark-note {
  max-width: 60rem;
  margin: 0;
}

.benchmark-tools {
  display: flex;
  align-items: center;
  gap: 0.6rem 1rem;
  flex-wrap: wrap;
}

.search {
  position: relative;
  display: flex;
  align-items: center;
  flex: 0 1 24rem;
  min-width: min(100%, 14rem);
}

.search .icon {
  position: absolute;
  left: 0.65rem;
  color: var(--faint);
  pointer-events: none;
}

.search .input {
  width: 100%;
  padding-left: 2.1rem;
}

.filters {
  display: flex;
  gap: 0.3rem;
  flex-wrap: wrap;
}

.filter {
  display: inline-flex;
  align-items: center;
  gap: 0.4rem;
  padding: 0.3rem 0.75rem;
  border: 1px solid var(--border-strong);
  border-radius: var(--radius-small);
  background: var(--raised);
  color: var(--muted);
  font-weight: 500;
  font-size: 0.86rem;
  cursor: pointer;
}

.filter:hover {
  color: var(--text);
  border-color: var(--text);
}

/* the pressed filter: ink with canvas text */
.filter[aria-pressed="true"] {
  border-color: var(--strong);
  background: var(--strong);
  color: var(--strong-text);
}

.count {
  font-size: 0.75rem;
  font-variant-numeric: tabular-nums;
  opacity: 0.75;
}

.problems {
  overflow: hidden;
}

.problem-list {
  margin: 0;
  padding: 0;
  list-style: none;
}

.problem-row {
  display: grid;
  grid-template-columns: minmax(0, 1fr) 7.5rem 5.5rem 5rem 5rem 8.5rem 6.5rem;
  gap: 1rem;
  align-items: center;
  padding: 0.65rem 1rem;
  border-bottom: 1px solid var(--border);
}

.problem-list .problem-row:last-child {
  border-bottom: 0;
}

.problem-list .problem-row:hover {
  background: var(--hover);
}

/* the problem which is open: the tint of the current item, marked by a vermilion bar */
.problem-row.current {
  background: var(--selected);
  box-shadow: inset 2px 0 0 var(--accent);
}

.problem-header {
  padding-block: 0.45rem;
  background: var(--surface);
  border-bottom-color: var(--border-strong);
  color: var(--muted);
  font-size: 0.78rem;
  font-weight: 600;
}

.num {
  text-align: right;
  font-variant-numeric: tabular-nums;
}

.problem-name {
  display: flex;
  flex-wrap: wrap;
  align-items: baseline;
  gap: 0.1rem 0.6rem;
  min-width: 0;
}

.problem-name .mono {
  font-weight: 600;
  font-size: 0.88rem;
  overflow-wrap: anywhere;
}

.citation {
  color: var(--faint);
  font-size: 0.8rem;
}

.description {
  flex-basis: 100%;
  margin: 0.1rem 0 0;
  color: var(--muted);
  font-size: 0.84rem;
  line-height: 1.45;
}

.outcome {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 0.25rem 0.4rem;
}

.encoding {
  color: var(--faint);
  font-size: 0.75rem;
}

.row-action {
  display: flex;
  justify-content: flex-end;
}

.unavailable {
  color: var(--faint);
  font-size: 0.8rem;
  text-align: right;
}

.no-problems {
  padding: 1.5rem 1rem;
  text-align: center;
  color: var(--muted);
}

@media (max-width: 1100px) {
  .examples {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }
}

@media (max-width: 1000px) {
  .problem-header {
    display: none;
  }

  .problem-row {
    grid-template-columns: repeat(4, minmax(0, 1fr));
    gap: 0.5rem 0.75rem;
  }

  .problem-name {
    grid-column: 1 / -1;
  }

  .problem-row > .num {
    display: grid;
    text-align: left;
  }

  .problem-row > .num::before {
    content: attr(data-label);
    color: var(--faint);
    font-size: 0.72rem;
  }

  .outcome {
    grid-column: 1 / 3;
  }

  .row-action {
    grid-column: 3 / -1;
  }
}

@media (max-width: 560px) {
  .examples {
    grid-template-columns: minmax(0, 1fr);
  }
}

@media (max-width: 760px) {
  .intro {
    flex-direction: column;
  }

  .intro h1 {
    font-size: 1.25rem;
  }

  .search {
    flex-basis: 100%;
  }
}
</style>
