<script setup>
// The global sensitivity of the objective and of chosen observables over the bounds of the
// estimated parameters: the indices of Sobol or the elementary effects of Morris as the plot of
// sbmlsim-fitplots, those of Morris also as a table per output, with the progress of the points
// as they are evaluated.
import { computed, inject, nextTick, ref, shallowRef, watch } from "vue";

import { analysisFigure, METHODS, morrisRows, sensitivityFraction } from "../core/analyses.js";
import { columnFormat, formatDuration } from "../core/format.js";
import { useClock } from "../clock.js";
import { loadFitPlots } from "../fitplots.js";
import { providePlots } from "../plots.js";
import Icon from "./Icon.vue";
import ParameterId from "./ParameterId.vue";
import PlotDialog from "./PlotDialog.vue";
import PlotGrid from "./PlotGrid.vue";
import SettingField from "./SettingField.vue";

const store = inject("store");
const { state } = store;
providePlots(() => state.problem.title);

// the settings of the open problem, which another problem replaces
const settings = computed(() => state.analysisSettings);
const summary = computed(() => state.problem.summary);
const sensitivity = computed(() => state.analyses.sensitivity);
const running = computed(() => state.busy === "sensitivity");
const now = useClock(() => running.value);

const method = computed(() => METHODS.find(({ value }) => value === settings.value.method) ?? METHODS[0]);
const d = computed(() => summary.value.parameters.length);
const observables = computed(() => (summary.value.tables.observables?.rows ?? []).map(({ observableId }) => observableId).filter(Boolean));

/** The evaluations of the points of the design: `d + 2` per base sample of Sobol, `d + 1` per trajectory of Morris. */
const evaluations = computed(() => {
  const text = String(settings.value.samples ?? "").trim();
  const samples = text === "" ? method.value.samples : Number(text);
  if (!Number.isInteger(samples) || samples < 2) return null;
  return samples * (d.value + (method.value.value === "sobol" ? 2 : 1));
});

// the samples of one method are no samples of the other: base samples of Sobol, trajectories of Morris
watch(
  () => settings.value.method,
  () => {
    settings.value.samples = "";
    clearError("samples");
  },
);

const allObservables = computed(() => observables.value.length > 0 && settings.value.observables.length === observables.value.length);
function chooseAll(all) {
  settings.value.observables = all ? [...observables.value] : [];
  clearError("outputs");
}

function clearError(field) {
  if (state.analysisErrors[field]) {
    const { [field]: _, ...rest } = state.analysisErrors;
    state.analysisErrors = rest;
  }
}

const result = ref(null);
/** Starts the analysis; on a narrow screen, where its progress is below the form, shows it. */
async function start() {
  const started = store.sensitivity();
  await nextTick();
  if (state.analyses.sensitivity?.status === "running" && window.matchMedia("(max-width: 960px)").matches) {
    result.value?.scrollIntoView({ behavior: "smooth", block: "start" });
  }
  await started;
}

const facts = computed(() => {
  const current = sensitivity.value;
  if (!current) return null;
  const progress = current.progress;
  const seconds = current.status === "running" ? (now.value - current.began) / 1000 : current.seconds;
  const done = current.value?.evaluations ?? progress?.done ?? 0;
  const total = current.value?.evaluations ?? progress?.total ?? null;
  const rate = progress && progress.seconds > 0 ? progress.done / progress.seconds : 0;
  return { done, total, seconds: seconds ?? 0, rate, fraction: current.status === "done" ? 1 : sensitivityFraction(progress) };
});

const label = (name) => (name === "objective" ? "Objective" : name);

const figure = shallowRef(null);
watch(
  () => sensitivity.value?.value,
  async (value) => {
    figure.value = null;
    if (!value) return;
    const title = value.method === "morris" ? "Elementary effects" : "Sobol indices";
    try {
      const fitPlots = await loadFitPlots();
      if (sensitivity.value?.value !== value) return;
      figure.value = analysisFigure({ key: "sensitivity", title, builder: "sensitivity", input: value, fitPlots });
    } catch (error) {
      figure.value = { key: "sensitivity", title, spec: null, note: null, error: error.message };
    }
  },
  { immediate: true },
);

/** The elementary effects of every output of Morris, the bar of mu* of the largest of its output. */
const morris = computed(() => {
  const value = sensitivity.value?.value;
  if (!value || value.method !== "morris") return null;
  return value.outputs.map((output) => {
    const rows = morrisRows(output, value.parameters);
    const largest = Math.max(0, ...rows.map(({ muStar }) => (Number.isFinite(muStar) ? muStar : 0)));
    // a format per column: its significant digits, in exponents for the very large or very small
    const format = Object.fromEntries(["muStar", "muStarConf", "mu", "sigma"].map((key) => [key, columnFormat(rows.map((row) => row[key]), 3)]));
    // the bootstrap gives the intervals of the objective and of an observable over its measurements
    const conf = rows.some(({ muStarConf }) => Number.isFinite(muStarConf));
    return { name: output.name, rows: rows.map((row) => ({ ...row, share: largest > 0 && Number.isFinite(row.muStar) ? row.muStar / largest : 0 })), format, conf };
  });
});
</script>

<template>
  <div class="sensitivity-grid">
    <form class="card" @submit.prevent="start">
      <div class="card-head"><h2><Icon name="sliders" /> Global sensitivity</h2></div>
      <div class="card-body form">
        <fieldset :disabled="running">
          <legend>Design</legend>
          <div class="row two">
            <label class="field">
              <span>Method</span>
              <select v-model="settings.method" name="method">
                <option v-for="option in METHODS" :key="option.value" :value="option.value">{{ option.label }}</option>
              </select>
            </label>
            <SettingField scope="analysis" field="samples" :label="method.value === 'sobol' ? 'Base samples' : 'Trajectories'" kind="whole" :min="2"
              :placeholder="String(method.samples)" :hint="`The ${method.unit} of the design, ${method.hint}`" />
          </div>
          <p class="field-hint">
            Uniform between the bounds on the scale of the fit, {{ method.hint }}<template v-if="evaluations !== null">:
            <b>{{ evaluations.toLocaleString("en") }}</b> evaluations of the problem</template>.
          </p>
        </fieldset>
        <fieldset :disabled="running">
          <legend>Outputs</legend>
          <label class="check"><input v-model="settings.objective" type="checkbox" name="objective" @change="clearError('outputs')" />The objective</label>
          <div v-if="observables.length > 0" class="choose">
            <span class="field-hint">Observables, over all their measurements: {{ settings.observables.length }} of {{ observables.length }}</span>
            <button class="button quiet small" type="button" @click="chooseAll(!allObservables)">{{ allObservables ? "None" : "All" }}</button>
          </div>
          <div v-if="observables.length > 0" class="choices" :class="{ invalid: state.analysisErrors.outputs }" role="group" aria-label="Observables"
            :aria-invalid="state.analysisErrors.outputs ? 'true' : undefined" :aria-describedby="state.analysisErrors.outputs ? 'outputs-error' : undefined">
            <label v-for="id in observables" :key="id" class="check" :title="id">
              <input v-model="settings.observables" type="checkbox" :value="id" name="observables" @change="clearError('outputs')" />
              <span class="mono">{{ id }}</span>
            </label>
          </div>
          <span v-if="state.analysisErrors.outputs" id="outputs-error" class="field-error">Choose {{ state.analysisErrors.outputs }}.</span>
        </fieldset>
      </div>
      <div class="actions">
        <button v-if="!running" class="button primary" type="submit" :disabled="state.busy !== null">
          <Icon name="play" />Analyse
        </button>
        <button v-else class="button danger" type="button" :disabled="sensitivity?.cancelling" @click="store.cancel()">
          <span v-if="sensitivity?.cancelling" class="spinner"></span><Icon v-else name="stop" />
          {{ sensitivity?.cancelling ? "Stopping" : "Cancel" }}
        </button>
      </div>
    </form>

    <div ref="result" class="sensitivity-result">
      <PlotDialog />
      <div v-if="!sensitivity" class="card">
        <div class="empty">
          <Icon name="chart" />
          <strong>No indices yet</strong>
          <span>Every point of the design is a simulation of every experiment of the problem, on the workers of the pool.</span>
        </div>
      </div>
      <template v-else>
        <div class="card">
          <div class="card-head">
            <h2>{{ sensitivity.options.method === "morris" ? "Morris" : "Sobol" }}</h2>
            <span role="status" aria-live="polite">
              <span v-if="sensitivity.status === 'running'" class="badge accent"><span class="spinner small"></span>Evaluating the points</span>
              <span v-else-if="sensitivity.status === 'stopped'" class="badge warn">Stopped</span>
              <span v-else-if="sensitivity.status === 'failed'" class="badge danger">Failed</span>
              <span v-else class="badge ok"><Icon name="check" />Done</span>
            </span>
          </div>
          <div class="card-body progress-body">
            <dl class="counters">
              <div><dt>Points</dt><dd>{{ facts.done.toLocaleString("en") }} <small v-if="facts.total !== null">/ {{ facts.total.toLocaleString("en") }}</small></dd></div>
              <div><dt>Per second</dt><dd>{{ facts.rate >= 100 ? Math.round(facts.rate).toLocaleString("en") : facts.rate.toFixed(1) }}</dd></div>
              <div>
                <dt>Failed</dt>
                <dd :class="{ attention: (sensitivity.value?.failed ?? 0) > 0 }">{{ sensitivity.value ? sensitivity.value.failed.toLocaleString("en") : "–" }}</dd>
              </div>
              <div><dt>Elapsed</dt><dd>{{ formatDuration(facts.seconds) }}</dd></div>
            </dl>
            <div class="bar" role="progressbar" aria-label="Points evaluated" aria-valuemin="0" aria-valuemax="100" :aria-valuenow="Math.round(100 * facts.fraction)">
              <span :style="{ width: `${100 * facts.fraction}%` }"></span>
            </div>
            <div v-if="sensitivity.value?.failed > 0" class="alert warn">
              <Icon name="alert" />
              <div>
                <p class="alert-title">The simulations of {{ sensitivity.value.failed.toLocaleString("en") }} of {{ sensitivity.value.evaluations.toLocaleString("en") }} points failed</p>
                <p class="alert-message">The indices leave them out.</p>
              </div>
            </div>
            <div v-if="sensitivity.status === 'stopped'" class="alert warn">
              <Icon name="alert" />
              <div>
                <p class="alert-title">The analysis was stopped</p>
                <p class="alert-message">The indices need every point of the design.</p>
              </div>
            </div>
            <div v-else-if="sensitivity.status === 'failed'" class="alert">
              <Icon name="alert" />
              <div>
                <p class="alert-title">The analysis failed</p>
                <p class="alert-message">{{ sensitivity.error }}</p>
              </div>
            </div>
          </div>
        </div>

        <PlotGrid v-if="figure" :figures="[{ figure, wide: true }]" />

        <section v-for="output in morris ?? []" :key="output.name" class="card">
          <div class="card-head">
            <h3 class="output" :class="{ mono: output.name !== 'objective' }">{{ label(output.name) }}</h3>
            <span class="card-note">elementary effects, by μ*</span>
          </div>
          <div class="scroll">
            <table class="grid">
              <thead>
                <tr>
                  <th>Parameter</th><th class="num" title="the mean of the absolute elementary effects">μ*</th><th class="share-head"></th>
                  <th v-if="output.conf" class="num" title="the interval of μ* of the bootstrap">± conf.</th>
                  <th class="num" title="the mean of the elementary effects">μ</th>
                  <th class="num" title="the standard deviation of the elementary effects">σ</th>
                </tr>
              </thead>
              <tbody>
                <tr v-for="row in output.rows" :key="row.id">
                  <td class="id"><ParameterId :id="row.id" /></td>
                  <td class="num mono">{{ output.format.muStar(row.muStar) }}</td>
                  <td class="share"><span class="track"><span :style="{ width: `${100 * row.share}%` }"></span></span></td>
                  <td v-if="output.conf" class="num mono faint">{{ output.format.muStarConf(row.muStarConf) }}</td>
                  <td class="num mono">{{ output.format.mu(row.mu) }}</td>
                  <td class="num mono">{{ output.format.sigma(row.sigma) }}</td>
                </tr>
              </tbody>
            </table>
          </div>
        </section>
      </template>
    </div>
  </div>
</template>

<style scoped>
.sensitivity-grid {
  display: grid;
  grid-template-columns: minmax(19rem, 25rem) minmax(0, 1fr);
  gap: 1.25rem;
  align-items: start;
}

.sensitivity-result {
  display: grid;
  grid-template-columns: minmax(0, 1fr);
  gap: 1.25rem;
  min-width: 0;
  scroll-margin-top: 3.5rem;
}

.card-head h2 {
  display: flex;
  align-items: center;
  gap: 0.45rem;
}

.card-head h2 .icon {
  color: var(--muted);
}

.choose {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 0.5rem;
}

.choices {
  display: grid;
  gap: 0.35rem;
  max-height: 15rem;
  overflow: auto;
  padding: 0.5rem 0.65rem;
  border: 1px solid var(--border);
  border-radius: var(--radius-small);
}

.choices.invalid {
  border-color: var(--danger);
}

.choices .check {
  min-width: 0;
  font-size: 0.84rem;
}

.choices .check span {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.progress-body {
  display: grid;
  gap: 0.9rem;
}

.attention {
  color: var(--warn);
}

.output {
  overflow-wrap: anywhere;
}

.id {
  overflow-wrap: break-word;
}

.faint {
  color: var(--faint);
}

.share-head {
  width: 30%;
}

.share {
  width: 30%;
  min-width: 5rem;
}

.track {
  display: block;
  height: 6px;
  background: var(--surface-strong);
  overflow: hidden;
}

/* the share of an index, a quantity and no signal: ink-muted */
.track span {
  display: block;
  height: 100%;
  background: var(--muted);
}

@media (max-width: 960px) {
  .sensitivity-grid {
    grid-template-columns: minmax(0, 1fr);
  }
}
</style>
