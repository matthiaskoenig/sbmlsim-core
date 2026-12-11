<script setup>
// The identifiability at a point, the best fit or the nominal values: the Fisher information with
// the standard error and the interval of every parameter and the correlations, and the profile
// likelihood of chosen parameters, drawn as its points come in, with the intervals it gives.
import { computed, inject, onBeforeUnmount, shallowRef, watch } from "vue";

import {
  analysisFigure,
  IDENTIFIABILITY,
  LEVELS,
  liveProfiles,
  MAX_POINTS,
  fisherRows,
  profileRows,
} from "../core/analyses.js";
import { columnFormat, formatDuration, formatNumber } from "../core/format.js";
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
const point = store.point;
const fisher = computed(() => state.analyses.fisher);
const profile = computed(() => state.analyses.profile);
const profiling = computed(() => state.busy === "profile");
const now = useClock(() => state.busy === "profile" || state.busy === "fisher");

/** The objective of the point, as the fit and the analyses give it. */
const objective = computed(() => point.value.objective ?? (fisher.value?.status === "done" ? fisher.value.value.objective : null));

const failedFit = computed(() => state.result !== null && point.value.source === "nominal");

// the Fisher information is quick: it is computed when the view shows and the engine is free,
// and again at another level
watch(
  () => [state.analyses.fisher, state.busy, state.problem],
  ([current, busy, problem]) => {
    if (problem && current === null && busy === null) store.fisher();
  },
  { immediate: true },
);
watch(
  () => settings.value.level,
  (level) => {
    if (fisher.value?.status === "done" && fisher.value.level !== level && state.busy === null) store.fisher();
  },
);

const fisherTable = computed(() => {
  if (fisher.value?.status !== "done") return null;
  const rows = fisherRows(fisher.value.value, summary.value);
  // a format per column: its significant digits, in exponents for the very large or very small
  const values = columnFormat(rows.map(({ value }) => value), 5);
  const errors = columnFormat(rows.map(({ error }) => error), 3);
  const lower = columnFormat(rows.map(({ lower }) => lower), 4);
  const upper = columnFormat(rows.map(({ upper }) => upper), 4);
  return { rows, values, errors, lower, upper };
});

const fisherFacts = computed(() => {
  if (fisher.value?.status !== "done") return null;
  const { rank, parameters, condition, n, level } = fisher.value.value;
  return { rank, d: parameters.length, condition, n, level };
});

const rankMessage = computed(() => {
  const missing = fisherFacts.value.d - fisherFacts.value.rank;
  const directions = missing === 1 ? "one direction" : `${missing} directions`;
  return `The data do not determine ${directions} of the parameters at this point: the profiles show which parameters are not identifiable.`;
});

const STATUS = {
  determined: { label: "determined", tone: "ok", hint: "the interval lies within the bounds" },
  wide: { label: "wide", tone: "warn", hint: "the interval passes a bound: the data determine the parameter poorly" },
  undetermined: { label: "not determined", tone: "danger", hint: "no standard error: the data do not determine the parameter" },
};

const correlation = shallowRef(null);
watch(
  () => fisher.value?.value,
  async (value) => {
    correlation.value = null;
    if (!value) return;
    try {
      const fitPlots = await loadFitPlots();
      if (fisher.value?.value !== value) return;
      correlation.value = analysisFigure({ key: "correlation", title: "Correlations", builder: "correlation", input: value, fitPlots });
    } catch (error) {
      correlation.value = { key: "correlation", title: "Correlations", spec: null, note: null, error: error.message };
    }
  },
  { immediate: true },
);

// the profiles: drawn from their points as they come, at most every quarter of a second, and
// from the answer of the engine once they ended
const profilesFigure = shallowRef(null);
let timer = null;
let last = 0;
async function drawProfiles() {
  timer = null;
  last = performance.now();
  const current = profile.value;
  if (!current || (current.value === null && current.minimum === null)) {
    profilesFigure.value = null;
    return;
  }
  const input =
    current.value ??
    liveProfiles({ progress: current.progress, summary: summary.value, x: current.point.x, minimum: current.minimum, level: current.level });
  try {
    const fitPlots = await loadFitPlots();
    if (profile.value !== current) return;
    profilesFigure.value = analysisFigure({ key: "profiles", title: "Profile likelihood", builder: "profiles", input, fitPlots });
  } catch (error) {
    profilesFigure.value = { key: "profiles", title: "Profile likelihood", spec: null, note: null, error: error.message };
  }
}
watch(
  () => [profile.value, profile.value?.version, profile.value?.minimum, profile.value?.status],
  ([current], [previous] = []) => {
    if (current !== previous) {
      clearTimeout(timer);
      timer = null;
      drawProfiles();
      return;
    }
    if (timer) return;
    timer = setTimeout(drawProfiles, Math.max(0, 250 - (performance.now() - last)));
  },
  { immediate: true },
);
onBeforeUnmount(() => clearTimeout(timer));

const profileFacts = computed(() => {
  const current = profile.value;
  if (!current) return null;
  void current.version;
  const { progress } = current;
  const seconds = current.status === "running" ? (now.value - current.began) / 1000 : current.seconds;
  return { points: progress.points.length, scansDone: progress.scansDone, scans: progress.scans, seconds };
});

const intervals = computed(() => {
  if (profile.value?.status !== "done") return null;
  const rows = profileRows(profile.value.value);
  const values = columnFormat(rows.map(({ value }) => value), 5);
  const lower = columnFormat(rows.map(({ lower }) => lower), 4);
  const upper = columnFormat(rows.map(({ upper }) => upper), 4);
  return { rows, values, lower, upper };
});

const allChosen = computed(() => settings.value.profileParameters.length === summary.value.parameters.length);
function chooseAll(all) {
  settings.value.profileParameters = all ? summary.value.parameters.map(({ id }) => id) : [];
  clearError("profileParameters");
}

function clearError(field) {
  if (state.analysisErrors[field]) {
    const { [field]: _, ...rest } = state.analysisErrors;
    state.analysisErrors = rest;
  }
}

const levelLabel = (level) => LEVELS.find(({ value }) => value === level)?.label ?? `${Math.round(level * 100)} %`;
</script>

<template>
  <div class="analysis">
    <section class="card point" aria-label="The point of the analyses">
      <div class="point-text">
        <Icon :name="point.source === 'fit' ? 'check' : 'flask'" />
        <p v-if="point.source === 'fit'">
          At the <b>best fit</b>: objective <b class="mono">{{ formatNumber(point.objective, 7) }}</b>, start {{ point.run + 1 }}<span
            v-if="point.stopped">, of a fit which was stopped</span>.
        </p>
        <p v-else-if="failedFit">At the <b>nominal values</b>: every start of the fit failed.</p>
        <p v-else>
          At the <b>nominal values</b><template v-if="objective !== null">: objective <b class="mono">{{ formatNumber(objective, 7) }}</b></template>.
          A fit moves the analyses to its best point.
        </p>
      </div>
      <div class="point-tools">
        <label class="field inline">
          <span>Confidence level</span>
          <select v-model="settings.level" name="level" :disabled="state.busy !== null">
            <option v-for="level in LEVELS" :key="level.value" :value="level.value">{{ level.label }}</option>
          </select>
        </label>
        <button v-if="point.source === 'nominal'" class="button small" type="button" @click="state.view = 'fit'">
          Fit the problem<Icon name="forward" />
        </button>
      </div>
    </section>

    <PlotDialog />

    <section aria-labelledby="fisher-title">
      <h2 id="fisher-title" class="section">Fisher information</h2>
      <div class="pair">
        <div class="card">
          <div class="card-head">
            <h3>Standard errors</h3>
            <span v-if="fisherFacts" class="card-note">intervals at {{ levelLabel(fisherFacts.level) }}, normal</span>
          </div>
          <div v-if="!fisher || fisher.status === 'running'" class="empty" role="status" aria-live="polite">
            <span class="spinner"></span>
            <span>{{ fisher ? "Computing the Fisher information from the central differences" : "Waiting for the engine" }}</span>
            <button v-if="fisher" class="button small" type="button" :disabled="fisher.cancelling" @click="store.cancel()">
              <span v-if="fisher.cancelling" class="spinner"></span><Icon v-else name="stop" />{{ fisher.cancelling ? "Stopping" : "Cancel" }}
            </button>
          </div>
          <div v-else-if="fisher.status !== 'done'" class="card-body">
            <div class="alert">
              <Icon name="alert" />
              <div>
                <p class="alert-title">The Fisher information could not be computed</p>
                <p class="alert-message">{{ fisher.error ?? "It was stopped." }}</p>
              </div>
              <button class="button small" type="button" :disabled="state.busy !== null" @click="store.fisher()">Again</button>
            </div>
          </div>
          <template v-else>
            <div class="card-body facts">
              <span class="fact"><span>Rank</span><b>{{ fisherFacts.rank }} <small>/ {{ fisherFacts.d }}</small></b></span>
              <span class="fact" title="the ratio of the largest to the smallest eigenvalue of the information">
                <span>Condition</span><b>{{ formatNumber(fisherFacts.condition, 3) }}</b>
              </span>
              <span class="fact"><span>Measurements</span><b>{{ fisherFacts.n }}</b></span>
            </div>
            <div v-if="fisherFacts.rank < fisherFacts.d" class="alert warn rank">
              <Icon name="alert" />
              <div>
                <p class="alert-title">The information has rank {{ fisherFacts.rank }} of {{ fisherFacts.d }}</p>
                <p class="alert-message">{{ rankMessage }}</p>
              </div>
            </div>
            <div class="scroll">
              <table class="grid">
                <thead>
                  <tr>
                    <th>Parameter</th><th class="num">Value</th><th class="num">Std. error</th>
                    <th class="num">Lower</th><th class="num">Upper</th><th></th>
                  </tr>
                </thead>
                <tbody>
                  <tr v-for="row in fisherTable.rows" :key="row.id">
                    <td class="id"><ParameterId :id="row.id" /></td>
                    <td class="num mono">{{ fisherTable.values(row.value) }}</td>
                    <td class="num mono" :title="`on the ${row.scale} scale of the fit`">
                      {{ fisherTable.errors(row.error) }}<small v-if="row.scale !== 'lin'" class="scale">{{ row.scale }}</small>
                    </td>
                    <td class="num mono">{{ fisherTable.lower(row.lower) }}</td>
                    <td class="num mono">{{ fisherTable.upper(row.upper) }}</td>
                    <td><span class="badge" :class="STATUS[row.status].tone" :title="STATUS[row.status].hint">{{ STATUS[row.status].label }}</span></td>
                  </tr>
                </tbody>
              </table>
            </div>
          </template>
        </div>
        <PlotGrid v-if="correlation" :figures="[{ figure: correlation, wide: true }]" />
        <div v-else class="card placeholder">
          <div class="empty"><Icon name="chart" /><span>The correlations of the parameters, once the Fisher information is there.</span></div>
        </div>
      </div>
    </section>

    <section aria-labelledby="profiles-title">
      <h2 id="profiles-title" class="section">Profile likelihood</h2>
      <div class="profile-grid">
        <form class="card profile-form" @submit.prevent="store.profile()">
          <div class="card-head"><h3><Icon name="sliders" /> Profiles</h3></div>
          <div class="card-body form">
            <fieldset :disabled="profiling">
              <legend>Parameters</legend>
              <div class="choose">
                <span class="field-hint">{{ settings.profileParameters.length }} of {{ summary.parameters.length }}</span>
                <button class="button quiet small" type="button" @click="chooseAll(!allChosen)">{{ allChosen ? "None" : "All" }}</button>
              </div>
              <div class="choices" :class="{ invalid: state.analysisErrors.profileParameters }" role="group" aria-label="Parameters to profile"
                :aria-invalid="state.analysisErrors.profileParameters ? 'true' : undefined"
                :aria-describedby="state.analysisErrors.profileParameters ? 'profileParameters-error' : undefined">
                <label v-for="parameter in summary.parameters" :key="parameter.id" class="check" :title="parameter.id">
                  <input v-model="settings.profileParameters" type="checkbox" :value="parameter.id" name="profileParameters"
                    @change="clearError('profileParameters')" />
                  <ParameterId :id="parameter.id" :detail="false" />
                </label>
              </div>
              <span v-if="state.analysisErrors.profileParameters" id="profileParameters-error" class="field-error">Choose {{ state.analysisErrors.profileParameters }}.</span>
            </fieldset>
            <fieldset :disabled="profiling">
              <legend>Walk</legend>
              <SettingField scope="analysis" field="maxPoints" label="Max points per side" kind="whole" :min="2" :placeholder="String(MAX_POINTS)"
                hint="The most points of the scan of a parameter below and above the point" />
              <p class="field-hint">Every point fits the other parameters again; a side ends at the threshold of {{ levelLabel(settings.level) }}, at a bound or after its points.</p>
            </fieldset>
          </div>
          <div class="actions">
            <button v-if="!profiling" class="button primary" type="submit" :disabled="state.busy !== null">
              <Icon name="play" />Profile
            </button>
            <button v-else class="button danger" type="button" :disabled="profile?.cancelling" @click="store.cancel()">
              <span v-if="profile?.cancelling" class="spinner"></span><Icon v-else name="stop" />
              {{ profile?.cancelling ? "Stopping" : "Cancel" }}
            </button>
          </div>
        </form>

        <div class="profile-result">
          <div v-if="!profile" class="card">
            <div class="empty">
              <Icon name="chart" />
              <strong>No profiles yet</strong>
              <span>Profile the parameters: every point is drawn as it is walked.</span>
            </div>
          </div>
          <template v-else>
            <div class="card">
              <div class="card-head">
                <h3>Progress</h3>
                <span role="status" aria-live="polite">
                  <span v-if="profile.status === 'running'" class="badge accent"><span class="spinner small"></span>{{ state.stage || "Profiling" }}</span>
                  <span v-else-if="profile.status === 'stopped'" class="badge warn">Stopped</span>
                  <span v-else-if="profile.status === 'failed'" class="badge danger">Failed</span>
                  <span v-else class="badge ok"><Icon name="check" />Done</span>
                </span>
              </div>
              <div class="card-body progress-body">
                <dl class="counters">
                  <div><dt>Points</dt><dd>{{ profileFacts.points }}</dd></div>
                  <div><dt>Sides done</dt><dd>{{ profileFacts.scansDone }} <small>/ {{ profileFacts.scans }}</small></dd></div>
                  <div><dt>Level</dt><dd>{{ levelLabel(profile.level) }}</dd></div>
                  <div><dt>Elapsed</dt><dd>{{ formatDuration(profileFacts.seconds ?? 0) }}</dd></div>
                </dl>
                <div class="bar" role="progressbar" aria-label="Profiles done" aria-valuemin="0" aria-valuemax="100"
                  :aria-valuenow="Math.round(100 * (profile.status === 'done' ? 1 : profile.fraction))">
                  <span :style="{ width: `${100 * (profile.status === 'done' ? 1 : profile.fraction)}%` }"></span>
                </div>
                <div v-if="profile.status === 'stopped'" class="alert warn">
                  <Icon name="alert" />
                  <div>
                    <p class="alert-title">The profiles were stopped</p>
                    <p class="alert-message">{{ profileFacts.points > 0 ? "Their points so far are drawn; the intervals need the whole profiles." : "They were stopped before their first point." }}</p>
                  </div>
                </div>
                <div v-else-if="profile.status === 'failed'" class="alert">
                  <Icon name="alert" />
                  <div>
                    <p class="alert-title">The profiles failed</p>
                    <p class="alert-message">{{ profile.error }}</p>
                  </div>
                </div>
              </div>
            </div>
            <PlotGrid v-if="profilesFigure" :figures="[{ figure: profilesFigure, wide: true }]" />
            <div v-else-if="profile.status === 'running'" class="card">
              <div class="empty"><span class="spinner"></span><span>{{ state.stage || "Evaluating the point" }}</span></div>
            </div>
            <div v-if="intervals" class="card">
              <div class="card-head">
                <h3>Intervals</h3>
                <span class="card-note">from the profiles, at {{ levelLabel(profile.level) }}</span>
              </div>
              <div class="scroll">
                <table class="grid">
                  <thead>
                    <tr>
                      <th>Parameter</th><th class="num">Value</th><th class="num">Lower</th><th class="num">Upper</th>
                      <th class="num">Points</th><th></th>
                    </tr>
                  </thead>
                  <tbody>
                    <tr v-for="row in intervals.rows" :key="row.id">
                      <td class="id"><ParameterId :id="row.id" /></td>
                      <td class="num mono">{{ intervals.values(row.value) }}</td>
                      <td class="num mono" :title="row.lower === null ? 'the profile does not reach the threshold below' : undefined">
                        {{ row.lower === null ? "open" : intervals.lower(row.lower) }}
                      </td>
                      <td class="num mono" :title="row.upper === null ? 'the profile does not reach the threshold above' : undefined">
                        {{ row.upper === null ? "open" : intervals.upper(row.upper) }}
                      </td>
                      <td class="num">{{ row.points }}</td>
                      <td>
                        <span class="badge" :class="IDENTIFIABILITY[row.identifiability]?.tone">
                          {{ IDENTIFIABILITY[row.identifiability]?.label ?? row.identifiability }}
                        </span>
                      </td>
                    </tr>
                  </tbody>
                </table>
              </div>
            </div>
          </template>
        </div>
      </div>
    </section>
  </div>
</template>

<style scoped>
.analysis {
  display: grid;
  grid-template-columns: minmax(0, 1fr);
  gap: 1.5rem;
}

.point {
  display: flex;
  align-items: center;
  justify-content: space-between;
  flex-wrap: wrap;
  gap: 0.6rem 1.25rem;
  padding: 0.65rem 1rem;
}

.point-text {
  display: flex;
  align-items: center;
  gap: 0.6rem;
  min-width: 0;
}

.point-text > .icon {
  flex: none;
  color: var(--accent);
}

.point-text p {
  margin: 0;
}

.point-tools {
  display: flex;
  align-items: center;
  gap: 0.75rem;
}

.field.inline {
  display: flex;
  align-items: center;
  gap: 0.5rem;
}

.field.inline select {
  width: auto;
}

.card-head h3 {
  display: flex;
  align-items: center;
  gap: 0.45rem;
}

.card-head h3 .icon {
  color: var(--accent);
}

.facts {
  display: flex;
  flex-wrap: wrap;
  gap: 0.5rem 1.5rem;
  padding-bottom: 0.75rem;
}

.fact {
  display: inline-flex;
  align-items: baseline;
  gap: 0.45rem;
  font-size: 0.86rem;
}

.fact > span {
  color: var(--muted);
}

.fact b {
  font-variant-numeric: tabular-nums;
}

.fact small {
  color: var(--muted);
  font-weight: 500;
}

.rank {
  margin: 0 1rem 0.85rem;
}

.id {
  overflow-wrap: break-word;
}

.scale {
  margin-left: 0.3rem;
  font-size: 0.72rem;
  color: var(--faint);
}

.placeholder {
  box-shadow: none;
  border-style: dashed;
  background: transparent;
}

.profile-grid {
  display: grid;
  grid-template-columns: minmax(17rem, 23rem) minmax(0, 1fr);
  gap: 1.25rem;
  align-items: start;
}

/* the form stays in sight beside the tall plot of many profiles */
.profile-form {
  position: sticky;
  top: 3.75rem;
}

.profile-result {
  display: grid;
  grid-template-columns: minmax(0, 1fr);
  gap: 1.25rem;
  min-width: 0;
}

.choose {
  display: flex;
  align-items: center;
  justify-content: space-between;
  margin-top: -0.5rem;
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

/* a long id ends in an ellipsis, its badge stays */
.choices .check :deep(.parameter-id) {
  min-width: 0;
}

.choices .check :deep(.name) {
  display: flex;
  align-items: center;
  min-width: 0;
}

.choices .check :deep(.name .mono) {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.choices .check :deep(.noise) {
  flex: none;
}

.progress-body {
  display: grid;
  gap: 0.9rem;
}

@media (max-width: 960px) {
  .profile-grid {
    grid-template-columns: minmax(0, 1fr);
  }

  .profile-form {
    position: static;
  }
}
</style>
