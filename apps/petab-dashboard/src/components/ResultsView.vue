<script setup>
// The result of the last fit: its metrics, the best parameters within their bounds, every run,
// and the plots of the fit report of sbmlsim-fitplots (`reportFigures`) in groups, each of which
// expands to the full window and downloads as SVG and PNG.
import { computed, inject, ref, shallowRef, watch } from "vue";

import { columnFormat, formatDuration, formatNumber } from "../core/format.js";
import { cardSpans, spansRow } from "../core/layout.js";
import { noiseGroups, ROLES } from "../core/noise.js";
import { REPORT_GROUPS, reportFigures } from "../core/report.js";
import { downloadBlob, fileName } from "../download.js";
import { providePlots } from "../plots.js";
import { loadHost, loadRenderer } from "../runtime.js";
import Icon from "./Icon.vue";
import ParameterId from "./ParameterId.vue";
import PlotDialog from "./PlotDialog.vue";
import PlotGrid from "./PlotGrid.vue";

const { state } = inject("store");
providePlots(() => state.problem.title);
const result = computed(() => state.result);
const summary = computed(() => state.problem.summary);

/** The objectives of the runs, the best one of the metrics with them: one format. */
const objectiveText = computed(() => columnFormat(result.value.runs.map(({ objective }) => objective), 7));

const metrics = computed(() => {
  const { best, runs, seconds, evaluation } = result.value;
  const converged = runs.filter(({ converged }) => converged).length;
  return [
    ["Best objective", objectiveText.value(best.objective), "negative log-likelihood (posterior with priors)"],
    ["Log-likelihood", objectiveText.value(evaluation?.llh ?? null), null],
    ["χ²", columnFormat([evaluation?.chi2], 6)(evaluation?.chi2 ?? null), null],
    ["Converged", `${converged} / ${runs.length}`, "runs which reached a tolerance"],
    ["Simulations", runs.reduce((n, run) => n + run.simulations, 0).toLocaleString("en"), null],
    ["Time", formatDuration(seconds), null],
  ];
});

const reference = computed(() => {
  const known = state.problem.reference;
  if (!known || !result.value.evaluation) return null;
  const llh = result.value.evaluation.llh;
  return { ...known, difference: llh - known.llh };
});

/** The position of a value in its bounds, from 0 to 1, on a log axis for positive bounds of decades. */
function position(value, lower, upper) {
  const log = lower > 0 && upper / lower >= 100;
  const [a, b, v] = log ? [Math.log10(lower), Math.log10(upper), Math.log10(Math.max(value, lower))] : [lower, upper, value];
  if (!(b > a)) return 0.5;
  return Math.min(1, Math.max(0, (v - a) / (b - a)));
}

/** The fitted values in one format, and the bounds in another. */
const valueText = computed(() => columnFormat(Array.from(result.value.best.x), 5));
const boundText = computed(() => columnFormat(summary.value.parameters.flatMap(({ lower, upper }) => [lower, upper]), 3));

const parameters = computed(() =>
  summary.value.parameters.map((parameter, k) => {
    const value = result.value.best.x[k];
    const at = position(value, parameter.lower, parameter.upper);
    return { ...parameter, value, at, edge: at < 0.005 || at > 0.995 };
  }),
);

/** The error groups of the best fit: the values of their noise parameters and the standardized
 * residuals of their measurements, none without noise parameters or an evaluation. */
const errorGroups = computed(() => {
  const noise = state.problem.noise;
  const evaluation = result.value.evaluation;
  if (!noise || noise.size === 0 || !evaluation) return null;
  // the values at the best fit, a noise parameter which is not estimated at its nominal value
  const values = new Map(state.problem.summary.tables.parameters.rows.map(({ parameterId, nominalValue }) => [parameterId, Number(nominalValue)]));
  summary.value.parameters.forEach(({ id }, k) => values.set(id, result.value.best.x[k]));
  let groups;
  try {
    groups = noiseGroups({ tables: summary.value.tables, noise, evaluation, values });
  } catch {
    // an evaluation which does not match the measurements has no residuals to show
    return null;
  }
  if (groups.length === 0) return null;
  const value = columnFormat(groups.flatMap(({ parameters }) => parameters.map(({ value }) => value)), 4);
  return { groups, value };
});

/** The runs by objective, the ones of no finite objective (failed starts) last, in their order. */
const runs = computed(() =>
  [...result.value.runs].sort((a, b) => {
    const [x, y] = [a.objective, b.objective].map((value) => (Number.isFinite(value) ? value : Infinity));
    return x === y ? a.index - b.index : x < y ? -1 : 1;
  }),
);

const figures = shallowRef([]);
const reportError = ref(null);
const drawing = ref(false);
watch(
  result,
  async (current) => {
    figures.value = [];
    reportError.value = null;
    drawing.value = true;
    try {
      const [core, plot] = await Promise.all([loadHost(), loadRenderer()]);
      if (state.result !== current) return;
      figures.value = reportFigures({
        summary: summary.value,
        result: current,
        evaluation: current.evaluation,
        // the dense prediction of the best fit, once the engine gives one; the prediction at the
        // times of the measurements without
        curves: current.curves ?? null,
        noise: state.problem.noise,
        fitPlots: core.createFitPlots({ plot }),
      });
    } catch (error) {
      if (state.result === current) reportError.value = error.message;
    } finally {
      if (state.result === current) drawing.value = false;
    }
  },
  { immediate: true },
);

/** The plots by group, those of a grid of panels, wide or alone in a card of the whole row. */
const groups = computed(() =>
  REPORT_GROUPS.map((group) => {
    const shown = figures.value.filter((figure) => figure.group === group.key);
    const spans = cardSpans(shown.map((figure) => figure.spec !== null && spansRow(figure.spec)));
    return { ...group, figures: shown.map((figure, k) => ({ figure, wide: spans[k] })) };
  }),
);

function download() {
  const payload = {
    problem: state.problem.title,
    parameters: summary.value.parameters.map(({ id }) => id),
    settings: { ...state.settings },
    result: result.value,
  };
  downloadBlob(new Blob([JSON.stringify(payload, null, 2)], { type: "application/json" }), `${fileName(state.problem.title, "fit")}.json`);
}
</script>

<template>
  <div class="results">
    <div v-if="result.stopped" class="alert warn">
      <Icon name="alert" />
      <div>
        <p class="alert-title">The fit was stopped</p>
        <p class="alert-message">The runs end at the best point they reached when they were stopped.</p>
      </div>
    </div>
    <div v-if="result.evaluationError" class="alert warn">
      <Icon name="alert" />
      <div>
        <p class="alert-title">The best point could not be evaluated</p>
        <p class="alert-message">{{ result.evaluationError }}</p>
      </div>
    </div>
    <div v-if="result.evaluation?.failures.length > 0" class="alert warn">
      <Icon name="alert" />
      <div>
        <p class="alert-title">{{ result.evaluation.failures.length }} simulations failed at the best point</p>
        <p class="alert-message">{{ result.evaluation.failures[0].message }}</p>
      </div>
    </div>

    <section class="card">
      <div class="card-head">
        <h2>Best fit</h2>
        <button class="button small" type="button" @click="download"><Icon name="download" />JSON</button>
      </div>
      <div class="card-body">
        <dl class="metrics">
          <div v-for="[label, value, hint] in metrics" :key="label" :title="hint ?? undefined">
            <dt>{{ label }}</dt>
            <dd>{{ value }}</dd>
          </div>
        </dl>
        <p v-if="reference" class="reference card-note">
          {{ reference.kind === "optimum" ? "The best known log-likelihood" : `The log-likelihood${reference.by ? ` of ${reference.by}` : ""} at the nominal values` }} is
          <b>{{ reference.llh }}</b>; this fit is
          <b :class="reference.difference >= -0.1 ? 'good' : 'off'">{{ reference.difference >= 0 ? "+" : "" }}{{ formatNumber(reference.difference, 3) }}</b>
          from it.
        </p>
      </div>
    </section>

    <div class="pair">
      <section class="card">
        <div class="card-head"><h2>Parameters</h2><span class="card-note">best fit within the bounds</span></div>
        <div class="scroll">
          <table class="grid">
            <thead>
              <tr><th>Parameter</th><th class="num">Value</th><th class="bounds-head">Bounds</th></tr>
            </thead>
            <tbody>
              <tr v-for="parameter in parameters" :key="parameter.id">
                <td class="id"><ParameterId :id="parameter.id" /></td>
                <td class="num mono">{{ valueText(parameter.value) }}</td>
                <td>
                  <div class="bounds">
                    <span class="bound num">{{ boundText(parameter.lower) }}</span>
                    <span class="track" :title="parameter.edge ? 'at a bound' : undefined">
                      <span class="dot" :class="{ edge: parameter.edge }" :style="{ left: `${parameter.at * 100}%` }"></span>
                    </span>
                    <span class="bound num">{{ boundText(parameter.upper) }}</span>
                  </div>
                </td>
              </tr>
            </tbody>
          </table>
        </div>
      </section>

      <section class="card">
        <div class="card-head"><h2>Runs</h2><span class="card-note">sorted by objective</span></div>
        <div class="scroll">
          <table class="grid">
            <thead>
              <tr>
                <th class="num">#</th><th class="num">Start</th><th class="num">Objective</th>
                <th class="num">Iter.</th><th class="num">Sims</th><th>Status</th>
              </tr>
            </thead>
            <tbody>
              <tr v-for="(run, rank) in runs" :key="run.index" :class="{ best: run.index === result.best.index }">
                <td class="num faint">{{ rank + 1 }}</td>
                <td class="num">{{ run.index + 1 }}</td>
                <td class="num">{{ objectiveText(run.objective) }}</td>
                <td class="num">{{ run.iterations }}</td>
                <td class="num">{{ run.simulations.toLocaleString("en") }}</td>
                <td>
                  <span class="badge" :class="run.converged ? 'ok' : run.error ? 'danger' : 'warn'" :title="run.error ?? undefined">
                    {{ run.status }}
                  </span>
                </td>
              </tr>
            </tbody>
          </table>
        </div>
      </section>
    </div>

    <section v-if="errorGroups" class="card">
      <div class="card-head">
        <h2>Noise</h2>
        <span class="card-note">standardized residuals r = (y - f) / sd by error group, of ln y for a log noise</span>
      </div>
      <div class="scroll">
        <table class="grid">
          <thead>
            <tr>
              <th>Error group</th><th>Noise</th><th>Parameters at the best fit</th>
              <th class="num" title="the observables whose noise the group is">Obs.</th>
              <th class="num" title="the measurements with a residual">n</th>
              <th class="num" title="the mean of the standardized residuals, near 0 without a bias">Mean r</th>
              <th class="num" title="the root mean square of the standardized residuals, near 1 where the noise fits the scatter of the data">RMS r</th>
            </tr>
          </thead>
          <tbody>
            <tr v-for="group in errorGroups.groups" :key="group.group">
              <td class="mono id">{{ group.group }}</td>
              <td class="nowrap">{{ group.kind ? `${group.kind} (${group.distribution})` : group.distribution }}</td>
              <td>
                <span v-for="parameter in group.parameters" :key="parameter.id" class="noise-value"
                  :title="parameter.role ? ROLES[parameter.role] : undefined">
                  <span class="mono id">{{ parameter.id }}</span> = <span class="mono">{{ errorGroups.value(parameter.value) }}</span>
                </span>
              </td>
              <td class="num">{{ group.observables }}</td>
              <td class="num">{{ group.n }}</td>
              <td class="num mono">{{ group.n > 0 ? formatNumber(group.mean, 3) : "–" }}</td>
              <td class="num mono">{{ group.n > 0 ? formatNumber(group.rms, 3) : "–" }}</td>
            </tr>
          </tbody>
        </table>
      </div>
    </section>

    <PlotDialog />
    <div v-if="reportError" class="alert">
      <Icon name="alert" />
      <div>
        <p class="alert-title">The plots of the fit report could not be drawn</p>
        <p class="alert-message">{{ reportError }}</p>
      </div>
    </div>
    <div v-else-if="drawing" class="drawing"><span class="spinner"></span>Drawing the plots of the fit report</div>
    <section v-for="group in groups" v-else :key="group.key" class="report-group" :aria-label="group.title">
      <h2 class="section">{{ group.title }}</h2>
      <PlotGrid :figures="group.figures" />
    </section>

  </div>
</template>

<style scoped>
.results {
  display: grid;
  grid-template-columns: minmax(0, 1fr);
  gap: 1.25rem;
}

.metrics {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(9rem, 1fr));
  gap: 0.75rem;
  margin: 0;
}

.metrics div {
  padding: 0.6rem 0.85rem;
  border-radius: var(--radius-small);
  background: var(--surface);
}

.metrics dt {
  font-size: 0.78rem;
  color: var(--muted);
}

.metrics dd {
  margin: 0.1rem 0 0;
  font-size: 1.2rem;
  font-weight: 600;
  font-variant-numeric: tabular-nums;
  white-space: nowrap;
}

.reference {
  margin: 0.85rem 0 0;
}

.good {
  color: var(--ok);
}

.off {
  color: var(--warn);
}

.id {
  overflow-wrap: break-word;
}

.faint {
  color: var(--faint);
}

.nowrap {
  white-space: nowrap;
}

.noise-value {
  display: block;
  white-space: nowrap;
}

.noise-value .id {
  white-space: normal;
}

.bounds-head {
  text-align: center !important;
}

.bounds {
  display: flex;
  align-items: center;
  gap: 0.5rem;
  min-width: 13rem;
}

.bound {
  width: 3.6rem;
  font-size: 0.75rem;
  color: var(--faint);
}

.bound:first-child {
  text-align: right;
}

.bound:last-child {
  text-align: left;
}

.track {
  position: relative;
  flex: 1;
  height: 4px;
  border-radius: 2px;
  background: var(--surface-strong);
}

.dot {
  position: absolute;
  top: 50%;
  width: 0.7rem;
  height: 0.7rem;
  border-radius: 50%;
  background: var(--accent);
  border: 2px solid var(--raised);
  transform: translate(-50%, -50%);
}

.dot.edge {
  background: var(--warn);
}

.drawing {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 0.5rem;
  padding: 2rem;
  color: var(--muted);
}
</style>
