<script setup>
// The fit: its settings beside its progress, the objective of every iteration of every start live.
import { computed, inject, nextTick, onBeforeUnmount, ref, shallowRef, watch } from "vue";

import { CONVERGED } from "../core/fitcore.js";
import { columnFormat, formatDuration, formatNumber } from "../core/format.js";
import { progressSpec } from "../core/progress.js";
import { ALGORITHMS } from "../core/settings.js";
import FigureView from "./FigureView.vue";
import Icon from "./Icon.vue";

const store = inject("store");
const { state } = store;

const settings = state.settings;
const defaults = computed(() => state.problem.summary.defaults);
const parameters = computed(() => state.problem.summary.parameters.length);
const fitting = computed(() => state.busy === "fitting");
const evolution = computed(() => settings.algorithm === "differentialEvolution");
const reopens = computed(() => {
  const opened = state.problem.openedWith;
  const value = (field) => (String(settings[field] ?? "").trim() === "" ? undefined : Number(settings[field]));
  return (
    value("relativeTolerance") !== opened.relativeTolerance ||
    value("absoluteTolerance") !== opened.absoluteTolerance ||
    Number(settings.workers) !== opened.workers
  );
});

const progress = ref(null);

/** Starts the fit; on a narrow screen, where the progress is below the settings, shows it. */
async function start() {
  const running = store.fit();
  await nextTick();
  if (state.fit && window.matchMedia("(max-width: 960px)").matches) {
    progress.value?.scrollIntoView({ behavior: "smooth", block: "start" });
  }
  await running;
}

function error(field) {
  return state.errors[field];
}

function clearError(field) {
  if (state.errors[field]) {
    const { [field]: _, ...rest } = state.errors;
    state.errors = rest;
  }
}

// the live figure and counters, drawn at most every quarter of a second
const spec = shallowRef(null);
let timer = null;
let last = 0;
function redraw() {
  timer = null;
  last = performance.now();
  const fit = state.fit;
  spec.value = fit ? progressSpec(fit.traces, { best: fit.best ?? undefined }) : null;
}
watch(
  () => state.fit?.version,
  () => {
    if (timer) return;
    timer = setTimeout(redraw, Math.max(0, 250 - (performance.now() - last)));
  },
  { immediate: true },
);

const now = ref(performance.now());
const clock = setInterval(() => {
  if (fitting.value) now.value = performance.now();
}, 250);
onBeforeUnmount(() => {
  clearInterval(clock);
  clearTimeout(timer);
});

const counters = computed(() => {
  const fit = state.fit;
  if (!fit) return null;
  const done = fit.done.filter(Boolean).length;
  const simulations = fit.simulations.reduce((a, b) => a + b, 0);
  const seconds = fitting.value ? (now.value - fit.began) / 1000 : fit.seconds;
  const best = fit.best === null ? null : (state.result?.best.objective ?? fit.latest[fit.best]);
  return {
    done,
    simulations,
    seconds,
    rate: seconds > 0 ? simulations / seconds : 0,
    best,
  };
});

/** The objectives of the starts, and the best of the counters with them, in one format. */
const objectiveText = computed(() => {
  void state.fit?.version;
  return columnFormat(state.result?.runs.map(({ objective }) => objective) ?? state.fit?.latest ?? [], 7);
});

const startRows = computed(() => {
  const fit = state.fit;
  if (!fit) return [];
  void fit.version;
  return fit.latest.map((objective, k) => ({
    start: k,
    iteration: Math.max(0, fit.traces[k].length - 1),
    objective: state.result?.runs[k]?.objective ?? objective,
    done: fit.done[k],
    best: fit.best === k,
    status: state.result?.runs[k]?.status,
    error: state.result?.runs[k]?.error ?? null,
  }));
});
</script>

<template>
  <div class="fit-grid">
    <form class="card settings" @submit.prevent="start">
      <div class="card-head">
        <h2><Icon name="sliders" /> Settings</h2>
      </div>
      <div class="card-body form">
        <fieldset :disabled="fitting">
          <legend>Starts</legend>
          <div class="row two">
            <label class="field" :class="{ invalid: error('starts') }">
              <span>Starts</span>
              <input v-model="settings.starts" type="number" min="1" step="1" required @input="clearError('starts')" />
              <span v-if="error('starts')" class="field-error">Must be {{ error("starts") }}.</span>
            </label>
            <label class="field" :class="{ invalid: error('seed') }">
              <span>Seed</span>
              <input v-model="settings.seed" type="number" min="0" step="1" @input="clearError('seed')" />
              <span v-if="error('seed')" class="field-error">Must be {{ error("seed") }}.</span>
            </label>
          </div>
          <p class="field-hint">The first start is the nominal point, the others are drawn in the bounds (log10 where they are positive).</p>
        </fieldset>

        <fieldset :disabled="fitting">
          <legend>Optimizer</legend>
          <label class="field">
            <span>Algorithm</span>
            <select v-model="settings.algorithm">
              <option v-for="algorithm in ALGORITHMS" :key="algorithm.value" :value="algorithm.value">{{ algorithm.label }}</option>
            </select>
          </label>
          <div class="row two">
            <label class="field" :class="{ invalid: error('maxIterations') }">
              <span>Max iterations</span>
              <input v-model="settings.maxIterations" type="number" min="1" step="1" :placeholder="String(defaults.maxIterations ?? 100)"
                @input="clearError('maxIterations')" />
              <span v-if="error('maxIterations')" class="field-error">Must be {{ error("maxIterations") }}.</span>
            </label>
            <label class="field" :class="{ invalid: error('maxSeconds') }">
              <span>Time limit (s)</span>
              <input v-model="settings.maxSeconds" type="number" min="0" step="any" placeholder="none" @input="clearError('maxSeconds')" />
              <span v-if="error('maxSeconds')" class="field-error">Must be {{ error("maxSeconds") }}.</span>
            </label>
          </div>
          <div class="row three">
            <label v-for="[field, label] in [['costTolerance', 'Cost tol.'], ['stepTolerance', 'Step tol.'], ['gradientTolerance', 'Gradient tol.']]"
              :key="field" class="field" :class="{ invalid: error(field) }">
              <span>{{ label }}</span>
              <input v-model="settings[field]" type="text" inputmode="decimal" :placeholder="formatNumber(defaults.fitTolerance)"
                @input="clearError(field)" />
              <span v-if="error(field)" class="field-error">Must be {{ error(field) }}.</span>
            </label>
          </div>
          <template v-if="evolution">
            <div class="row two">
              <label class="field" :class="{ invalid: error('population') }">
                <span>Population</span>
                <input v-model="settings.population" type="number" min="4" step="1" :placeholder="String(Math.max(5, 15 * parameters))"
                  @input="clearError('population')" />
                <span v-if="error('population')" class="field-error">Must be {{ error("population") }}.</span>
              </label>
              <label class="field" :class="{ invalid: error('evolutionSeed') }">
                <span>Evolution seed</span>
                <input v-model="settings.evolutionSeed" type="number" min="0" step="1" @input="clearError('evolutionSeed')" />
                <span v-if="error('evolutionSeed')" class="field-error">Must be {{ error("evolutionSeed") }}.</span>
              </label>
            </div>
            <div class="row two">
              <label class="field" :class="{ invalid: error('mutation') }">
                <span>Mutation</span>
                <input v-model="settings.mutation" type="text" inputmode="decimal" placeholder="0.5 to 1, dithered" @input="clearError('mutation')" />
                <span v-if="error('mutation')" class="field-error">Must be {{ error("mutation") }}.</span>
              </label>
              <label class="field" :class="{ invalid: error('crossover') }">
                <span>Crossover</span>
                <input v-model="settings.crossover" type="text" inputmode="decimal" placeholder="0.7" @input="clearError('crossover')" />
                <span v-if="error('crossover')" class="field-error">Must be {{ error("crossover") }}.</span>
              </label>
            </div>
            <label class="check"><input v-model="settings.polish" type="checkbox" />Polish the best member with the trust region</label>
          </template>
        </fieldset>

        <fieldset :disabled="fitting">
          <legend>Simulation</legend>
          <div class="row three">
            <label class="field" :class="{ invalid: error('relativeTolerance') }">
              <span>Relative tol.</span>
              <input v-model="settings.relativeTolerance" type="text" inputmode="decimal" :placeholder="formatNumber(defaults.relativeTolerance)"
                @input="clearError('relativeTolerance')" />
              <span v-if="error('relativeTolerance')" class="field-error">Must be {{ error("relativeTolerance") }}.</span>
            </label>
            <label class="field" :class="{ invalid: error('absoluteTolerance') }">
              <span>Absolute tol.</span>
              <input v-model="settings.absoluteTolerance" type="text" inputmode="decimal"
                :placeholder="defaults.absoluteTolerance === null ? 'per state' : formatNumber(defaults.absoluteTolerance)"
                @input="clearError('absoluteTolerance')" />
              <span v-if="error('absoluteTolerance')" class="field-error">Must be {{ error("absoluteTolerance") }}.</span>
            </label>
            <label class="field" :class="{ invalid: error('workers') }">
              <span>Workers</span>
              <input v-model="settings.workers" type="number" min="1" step="1" @input="clearError('workers')" />
              <span v-if="error('workers')" class="field-error">Must be {{ error("workers") }}.</span>
            </label>
          </div>
          <p class="field-hint" :class="{ attention: reopens }">
            {{ reopens ? "These settings changed: the problem is opened again before the fit." : "An empty field is the default of the engine, shown in grey." }}
          </p>
        </fieldset>
      </div>
      <div class="actions">
        <button v-if="!fitting" class="button primary" type="submit" :disabled="state.busy !== null">
          <Icon name="play" />Start the fit
        </button>
        <button v-else class="button danger" type="button" :disabled="state.fit?.cancelling" @click="store.cancel()">
          <span v-if="state.fit?.cancelling" class="spinner"></span><Icon v-else name="stop" />
          {{ state.fit?.cancelling ? "Stopping" : "Cancel" }}
        </button>
      </div>
    </form>

    <section ref="progress" class="card progress">
      <div class="card-head">
        <h2><Icon name="chart" /> Progress</h2>
        <span role="status" aria-live="polite">
          <span v-if="fitting" class="badge accent"><span class="spinner small"></span>{{ state.stage || "Fitting" }}</span>
          <span v-else-if="state.busy === 'opening'" class="badge accent"><span class="spinner small"></span>{{ state.stage || "Opening the problem" }}</span>
          <span v-else-if="state.result?.stopped" class="badge warn">Stopped</span>
          <span v-else-if="state.result" class="badge ok"><Icon name="check" />Done</span>
        </span>
      </div>
      <div v-if="!state.fit && state.busy === 'opening'" class="empty">
        <span class="spinner"></span>
        <strong>Opening the problem with the new settings</strong>
        <span>{{ state.stage }}</span>
      </div>
      <div v-else-if="!state.fit" class="empty">
        <Icon name="chart" />
        <strong>No fit yet</strong>
        <span>Start a fit: the objective of every iteration of every start is drawn here as it runs.</span>
      </div>
      <div v-else class="card-body progress-body">
        <dl class="counters">
          <div><dt>Starts done</dt><dd>{{ counters.done }} <small>/ {{ state.fit.starts }}</small></dd></div>
          <div><dt>Best objective</dt><dd>{{ objectiveText(counters.best) }}</dd></div>
          <div><dt>Simulations</dt><dd>{{ counters.simulations.toLocaleString("en") }}</dd></div>
          <div><dt>Per second</dt><dd>{{ counters.rate >= 100 ? Math.round(counters.rate).toLocaleString("en") : counters.rate.toFixed(1) }}</dd></div>
          <div><dt>Elapsed</dt><dd>{{ formatDuration(counters.seconds) }}</dd></div>
        </dl>
        <div class="bar" role="progressbar" aria-label="Starts done" :aria-valuenow="counters.done" aria-valuemin="0" :aria-valuemax="state.fit.starts">
          <span :style="{ width: `${(100 * counters.done) / state.fit.starts}%` }"></span>
        </div>
        <FigureView v-if="spec" :spec="spec" :height="300" label="Objective against iteration of every start" />
        <div v-else class="waiting"><span class="spinner"></span>Evaluating the starts</div>
        <div class="starts">
          <table>
            <thead>
              <tr><th>Start</th><th class="num">Iteration</th><th class="num">Objective</th><th>State</th></tr>
            </thead>
            <tbody>
              <tr v-for="row in startRows" :key="row.start" :class="{ best: row.best }">
                <td>{{ row.start + 1 }}<span v-if="row.start === 0" class="faint"> nominal</span></td>
                <td class="num">{{ row.iteration }}</td>
                <td class="num mono">{{ objectiveText(row.objective) }}</td>
                <td>
                  <span v-if="row.status" class="badge" :class="CONVERGED.has(row.status) ? 'ok' : row.status === 'Failed' ? 'danger' : 'warn'"
                    :title="row.error ?? undefined">{{ row.status }}</span>
                  <span v-else-if="row.done" class="badge ok">done</span>
                  <span v-else-if="fitting" class="badge accent">running</span>
                  <span v-else class="badge">stopped</span>
                  <span v-if="row.best" class="badge ok best-badge">best</span>
                </td>
              </tr>
            </tbody>
          </table>
        </div>
        <div v-if="state.result && !fitting" class="result-link">
          <button class="button primary" type="button" @click="state.view = 'results'">See the results<Icon name="forward" /></button>
        </div>
      </div>
    </section>
  </div>
</template>

<style scoped>
.fit-grid {
  display: grid;
  grid-template-columns: minmax(19rem, 25rem) minmax(0, 1fr);
  gap: 1.25rem;
  align-items: start;
}

.card-head h2 {
  display: flex;
  align-items: center;
  gap: 0.45rem;
}

.card-head h2 .icon {
  color: var(--accent);
}

.form {
  display: grid;
  gap: 1rem;
}

fieldset {
  display: grid;
  gap: 0.6rem;
  margin: 0;
  padding: 0;
  border: 0;
  min-width: 0;
}

legend {
  margin-bottom: 0.5rem;
  padding: 0;
  font-size: 0.75rem;
  font-weight: 600;
  letter-spacing: 0.06em;
  text-transform: uppercase;
  color: var(--muted);
}

.row {
  display: grid;
  gap: 0.6rem;
}

.row.two {
  grid-template-columns: repeat(2, minmax(0, 1fr));
}

.row.three {
  grid-template-columns: repeat(3, minmax(0, 1fr));
}

.field-hint {
  margin: 0;
}

.field-hint.attention {
  color: var(--warn);
}

.actions {
  display: flex;
  justify-content: flex-end;
  padding: 0.75rem 1rem;
  border-top: 1px solid var(--border);
}

.actions .button {
  min-width: 9rem;
}

.progress {
  scroll-margin-top: 3.5rem;
}

.progress-body {
  display: grid;
  gap: 1rem;
}

.counters {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(7.5rem, 1fr));
  gap: 0.6rem;
  margin: 0;
}

.counters div {
  padding: 0.5rem 0.75rem;
  border-radius: var(--radius-small);
  background: var(--surface);
}

.counters dt {
  font-size: 0.75rem;
  color: var(--muted);
}

.counters dd {
  margin: 0.1rem 0 0;
  font-size: 1.15rem;
  font-weight: 600;
  font-variant-numeric: tabular-nums;
  white-space: nowrap;
}

.counters small {
  font-size: 0.8rem;
  font-weight: 500;
  color: var(--muted);
}

.bar {
  height: 4px;
  border-radius: 2px;
  background: var(--surface-strong);
  overflow: hidden;
}

.bar span {
  display: block;
  height: 100%;
  background: var(--accent);
  transition: width 0.3s;
}

.waiting {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 0.5rem;
  min-height: 300px;
  color: var(--muted);
}

.spinner.small {
  width: 0.75rem;
  height: 0.75rem;
}

.starts {
  max-height: 16rem;
  overflow: auto;
  border: 1px solid var(--border);
  border-radius: var(--radius-small);
}

.starts table {
  width: 100%;
  border-collapse: separate;
  border-spacing: 0;
  font-size: 0.85rem;
}

.starts th {
  position: sticky;
  top: 0;
  padding: 0.4rem 0.75rem;
  background: var(--surface);
  border-bottom: 1px solid var(--border);
  text-align: left;
  font-size: 0.78rem;
  font-weight: 600;
  color: var(--muted);
}

.starts th.num {
  text-align: right;
}

.starts td {
  padding: 0.3rem 0.75rem;
  white-space: nowrap;
  border-bottom: 1px solid var(--border);
}

.starts tr:last-child td {
  border-bottom: 0;
}

.starts tr.best td {
  background: var(--accent-softer);
}

.faint {
  color: var(--faint);
  font-size: 0.8em;
}

.best-badge {
  margin-left: 0.3rem;
}

.result-link {
  display: flex;
  justify-content: flex-end;
}

@media (max-width: 960px) {
  .fit-grid {
    grid-template-columns: minmax(0, 1fr);
  }
}
</style>
