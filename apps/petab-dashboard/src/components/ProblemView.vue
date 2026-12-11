<script setup>
// The problem: the open one with its summary, and how to open another, an example or an upload
// of files, a folder or a zip.
import { computed, inject, ref } from "vue";

import { EXAMPLES } from "../core/examples.js";
import { columnFormat } from "../core/format.js";
import Icon from "./Icon.vue";
import ParameterId from "./ParameterId.vue";

const store = inject("store");
const { state } = store;

const dragging = ref(false);
const filesInput = ref(null);
const folderInput = ref(null);

const problem = computed(() => state.problem);
const opening = computed(() => state.busy === "opening");
const busy = computed(() => state.busy !== null);

const stats = computed(() => {
  const summary = problem.value?.summary;
  if (!summary) return [];
  return [
    ["Models", summary.models.length],
    ["Measurements", summary.measurements],
    ["Simulations", summary.simulations],
    ["Estimated parameters", summary.parameters.length],
    ...noiseStat(summary, problem.value.noise),
    ["Workers", problem.value.workers],
  ];
});

/** The count of the estimated noise parameters, none where there are none. */
function noiseStat(summary, noise) {
  const n = summary.parameters.filter(({ id }) => noise?.has(id)).length;
  return n > 0 ? [["Noise parameters", n]] : [];
}

/** The nominal values and the bounds of the estimated parameters, each column in one format. */
const formats = computed(() => {
  const parameters = problem.value?.summary.parameters ?? [];
  return Object.fromEntries(["nominal", "lower", "upper"].map((key) => [key, columnFormat(parameters.map((p) => p[key]), 5)]));
});

function referenceText(reference) {
  if (!reference) return null;
  return reference.kind === "optimum"
    ? `best known log-likelihood ${reference.llh}`
    : `log-likelihood ${reference.llh} at the nominal values`;
}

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
  const entries = items.map((item) => item.webkitGetAsEntry?.()).filter(Boolean);
  const chosen = entries.length > 0 ? (await Promise.all(entries.map((entry) => walk(entry)))).flat() : [...event.dataTransfer.files];
  if (chosen.length > 0) await store.openUpload(chosen);
}

function leave(event) {
  if (!event.currentTarget.contains(event.relatedTarget)) dragging.value = false;
}
</script>

<template>
  <section v-if="opening" class="card loading" aria-live="polite">
    <span class="spinner big"></span>
    <div>
      <p class="loading-title">Opening the problem</p>
      <p class="card-note">{{ state.stage || "Starting the engine" }}</p>
    </div>
  </section>

  <section v-else-if="problem" class="card overview">
    <div class="overview-head">
      <div class="overview-title">
        <span class="badge" :class="problem.source === 'example' ? 'accent' : ''">
          {{ problem.source === "example" ? "Example" : "Upload" }}
        </span>
        <h1>{{ problem.title }}</h1>
        <p v-if="problem.example" class="card-note">{{ problem.example.citation }}</p>
      </div>
      <div class="overview-actions">
        <button class="button" type="button" @click="state.view = 'tables'"><Icon name="table" />Explore the tables</button>
        <button class="button primary" type="button" :disabled="busy" @click="state.view = 'fit'"><Icon name="play" />Fit</button>
      </div>
    </div>
    <dl class="stats">
      <div v-for="[label, value] in stats" :key="label" class="stat">
        <dt>{{ label }}</dt>
        <dd>{{ value }}</dd>
      </div>
    </dl>
    <div v-if="problem.fallback" class="alert warn">
      <Icon name="alert" />
      <p class="alert-message">{{ problem.fallback }}</p>
    </div>
    <div class="overview-grid">
      <div>
        <h2 class="section">Estimated parameters</h2>
        <div class="mini-table">
          <table>
            <thead>
              <tr><th>Parameter</th><th class="num">Nominal</th><th class="num">Lower</th><th class="num">Upper</th></tr>
            </thead>
            <tbody>
              <tr v-for="parameter in problem.summary.parameters" :key="parameter.id">
                <td class="id"><ParameterId :id="parameter.id" /></td>
                <td class="num mono">{{ formats.nominal(parameter.nominal) }}</td>
                <td class="num mono">{{ formats.lower(parameter.lower) }}</td>
                <td class="num mono">{{ formats.upper(parameter.upper) }}</td>
              </tr>
            </tbody>
          </table>
        </div>
      </div>
      <div>
        <h2 class="section">Models and YAML</h2>
        <ul class="models">
          <li v-for="model in problem.summary.models" :key="model" class="mono">{{ model }}</li>
        </ul>
        <details class="yaml">
          <summary>{{ problem.yaml }}</summary>
          <pre>{{ problem.yamlText }}</pre>
        </details>
        <p v-if="problem.example?.note" class="card-note note">{{ problem.example.note }}</p>
      </div>
    </div>
  </section>

  <section v-else class="intro">
    <h1>Explore and fit a PEtab problem</h1>
    <p>
      Open an example or your own problem of PEtab v2. Its tables are linked to each other, and a fit runs the
      engine of sbmlsim-core on the workers of this page: nothing leaves your machine.
    </p>
  </section>

  <section class="open-grid">
    <div>
      <h2 class="section">{{ problem ? "Open another example" : "Examples" }}</h2>
      <div class="examples">
        <article v-for="example in EXAMPLES" :key="example.id" class="card example"
          :class="{ current: problem?.example?.id === example.id }">
          <div class="example-body">
            <h3><Icon name="flask" />{{ example.title }}</h3>
            <p class="card-note">{{ example.citation }}</p>
            <p class="example-note">{{ example.note }}</p>
            <p v-if="example.reference" class="example-ref">{{ referenceText(example.reference) }}</p>
          </div>
          <div class="example-foot">
            <span v-if="problem?.example?.id === example.id" class="badge ok"><Icon name="check" />Open</span>
            <button v-else class="button small" type="button" :disabled="busy" @click="store.openExample(example.id)">
              Open
            </button>
          </div>
        </article>
      </div>
    </div>
    <div>
      <h2 class="section">Your problem</h2>
      <div class="dropzone card" :class="{ dragging }" @dragover.prevent="dragging = true" @dragenter.prevent="dragging = true"
        @dragleave="leave" @drop.prevent="drop">
        <Icon name="upload" class="drop-icon" />
        <p class="drop-title">Drop the files of a problem here</p>
        <p class="card-note">Its YAML, TSV tables and SBML models, as files, a folder or a zip. PEtab v2 only.</p>
        <div class="drop-actions">
          <button class="button small" type="button" :disabled="busy" @click="filesInput.click()"><Icon name="file" />Files or zip</button>
          <button class="button small" type="button" :disabled="busy" @click="folderInput.click()"><Icon name="folder" />Folder</button>
        </div>
        <input ref="filesInput" class="sr-only" type="file" multiple accept=".yaml,.yml,.tsv,.xml,.sbml,.zip" tabindex="-1"
          aria-label="Files or zip of a PEtab problem" @change="choose" />
        <input ref="folderInput" class="sr-only" type="file" webkitdirectory tabindex="-1" aria-label="Folder of a PEtab problem"
          @change="choose" />
      </div>
    </div>
  </section>
</template>

<style scoped>
.loading {
  display: flex;
  align-items: center;
  gap: 1rem;
  padding: 1.5rem;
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

.intro h1,
.overview h1 {
  margin: 0;
  font-size: 1.45rem;
  font-weight: 650;
  letter-spacing: -0.01em;
  overflow-wrap: anywhere;
}

.intro p {
  max-width: 48rem;
  margin: 0.4rem 0 0;
  color: var(--muted);
}

.overview {
  display: grid;
  gap: 1.1rem;
  padding: 1.25rem;
}

.overview-head {
  display: flex;
  justify-content: space-between;
  gap: 1rem;
  flex-wrap: wrap;
}

.overview-title {
  display: grid;
  gap: 0.3rem;
  justify-items: start;
  min-width: 0;
}

.overview-title .card-note {
  margin: 0;
}

.overview-actions {
  display: flex;
  gap: 0.5rem;
  align-items: flex-start;
  flex-wrap: wrap;
}

.stats {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(9rem, 1fr));
  gap: 0.75rem;
  margin: 0;
}

.stat {
  padding: 0.65rem 0.85rem;
  border-radius: var(--radius-small);
  background: var(--surface);
}

.stat dt {
  font-size: 0.78rem;
  color: var(--muted);
}

.stat dd {
  margin: 0.1rem 0 0;
  font-size: 1.35rem;
  font-weight: 600;
  font-variant-numeric: tabular-nums;
}

.overview-grid {
  display: grid;
  grid-template-columns: minmax(0, 3fr) minmax(0, 2fr);
  gap: 1.25rem;
}

.mini-table {
  max-height: 22rem;
  overflow: auto;
  border: 1px solid var(--border);
  border-radius: var(--radius-small);
}

.mini-table table {
  width: 100%;
  border-collapse: collapse;
  font-size: 0.88rem;
}

.mini-table th {
  position: sticky;
  top: 0;
  padding: 0.4rem 0.7rem;
  background: var(--surface);
  border-bottom: 1px solid var(--border);
  text-align: left;
  font-weight: 600;
  font-size: 0.8rem;
  color: var(--muted);
}

.mini-table th.num {
  text-align: right;
}

.mini-table td {
  padding: 0.35rem 0.7rem;
  border-bottom: 1px solid var(--border);
}

.mini-table tr:last-child td {
  border-bottom: 0;
}

.id {
  overflow-wrap: break-word;
}

.models {
  margin: 0 0 0.75rem;
  padding: 0;
  list-style: none;
  display: flex;
  flex-wrap: wrap;
  gap: 0.4rem;
}

.models li {
  padding: 0.15rem 0.55rem;
  border-radius: var(--radius-small);
  background: var(--surface-strong);
  overflow-wrap: anywhere;
}

.yaml {
  border: 1px solid var(--border);
  border-radius: var(--radius-small);
}

.yaml summary {
  padding: 0.45rem 0.7rem;
  cursor: pointer;
  font-family: var(--mono);
  font-size: 0.85rem;
}

.yaml pre {
  margin: 0;
  max-height: 18rem;
  overflow: auto;
  padding: 0.7rem;
  border-top: 1px solid var(--border);
  background: var(--surface);
  font: 0.8rem/1.5 var(--mono);
}

.note {
  margin: 0.75rem 0 0;
}

.open-grid {
  display: grid;
  grid-template-columns: minmax(0, 2fr) minmax(16rem, 1fr);
  gap: 1.25rem;
}

.examples {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(15rem, 1fr));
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

.example.current {
  border-color: var(--accent);
  background: var(--accent-softer);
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
  color: var(--accent);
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
}

.dropzone {
  display: grid;
  justify-items: center;
  gap: 0.35rem;
  padding: 1.75rem 1.25rem;
  border: 2px dashed var(--border-strong);
  box-shadow: none;
  text-align: center;
  transition: border-color 0.12s, background 0.12s;
}

.dropzone.dragging {
  border-color: var(--accent);
  background: var(--accent-soft);
}

.drop-icon {
  width: 2rem;
  height: 2rem;
  color: var(--accent);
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

@media (max-width: 900px) {
  .overview-grid,
  .open-grid {
    grid-template-columns: minmax(0, 1fr);
  }
}
</style>
