<script setup>
// The shell of the dashboard: the header with the open problem, the tabs of its views, the
// error of the last action, and the views. The query of the page links to an example or a
// problem of the benchmark collection (`?example=<id>`, `?benchmark=<id>`), which it opens.
import { computed, nextTick, onBeforeUnmount, onMounted, provide, ref, watch } from "vue";

import AppFooter from "./components/AppFooter.vue";
import FitView from "./components/FitView.vue";
import Icon from "./components/Icon.vue";
import IdentifiabilityView from "./components/IdentifiabilityView.vue";
import LandingView from "./components/LandingView.vue";
import ProblemPage from "./components/ProblemPage.vue";
import ResultsView from "./components/ResultsView.vue";
import SensitivityView from "./components/SensitivityView.vue";
import { Engine } from "./engine.js";
import { createStore, linkedProblem, problemLink, VIEWS } from "./store.js";

const store = createStore({ engine: new Engine(), cores: navigator.hardwareConcurrency || 4, base: import.meta.env.BASE_URL });
provide("store", store);
const { state } = store;

const embedded = window.self !== window.top;
const fullscreen = ref(false);

const enabled = computed(() => ({
  problem: true,
  fit: Boolean(state.problem),
  results: Boolean(state.result),
  identifiability: Boolean(state.problem),
  sensitivity: Boolean(state.problem),
}));

/** The view whose work runs: its tab shows a spinner. */
const RUNS = { fitting: "fit", fisher: "identifiability", profile: "identifiability", sensitivity: "sensitivity" };

const chips = computed(() => {
  const summary = state.problem?.summary;
  if (!summary) return [];
  return [
    [summary.models.length, summary.models.length === 1 ? "model" : "models"],
    [summary.measurements, "measurements"],
    [summary.simulations, summary.simulations === 1 ? "simulation" : "simulations"],
    [summary.parameters.length, "estimated"],
  ];
});

/** The query of the link to the open problem, which the address of the page carries. */
const link = computed(() => problemLink(state.problem));
watch(link, (query) => {
  const url = new URL(window.location.href);
  url.search = query;
  if (url.href !== window.location.href) window.history.replaceState(window.history.state, "", url);
});

/** The page which opens a problem shows, the one of the open problem otherwise. */
const landing = computed(() => state.view === "open" || (state.view === "problem" && !state.problem));

// the tab of the view shown is in sight, also where the tabs scroll on a narrow screen
watch(
  () => state.view,
  async (view) => {
    await nextTick();
    document.getElementById(`tab-${view}`)?.scrollIntoView?.({ block: "nearest", inline: "nearest" });
  },
);

function show(view) {
  if (enabled.value[view]) state.view = view;
}

function onKey(event, k) {
  const keys = VIEWS.filter(({ key }) => enabled.value[key]).map(({ key }) => key);
  const at = keys.indexOf(VIEWS[k].key);
  if (event.key !== "ArrowRight" && event.key !== "ArrowLeft") return;
  const next = keys[(at + (event.key === "ArrowRight" ? 1 : keys.length - 1)) % keys.length];
  show(next);
  document.getElementById(`tab-${next}`)?.focus();
}

async function toggleFullscreen() {
  if (document.fullscreenElement) await document.exitFullscreen();
  else await document.documentElement.requestFullscreen?.();
}

const onFullscreen = () => (fullscreen.value = Boolean(document.fullscreenElement));
onMounted(() => {
  document.addEventListener("fullscreenchange", onFullscreen);
  const linked = linkedProblem(window.location.search);
  if (linked) store.openLinked(linked);
});
onBeforeUnmount(() => document.removeEventListener("fullscreenchange", onFullscreen));
</script>

<template>
  <div class="shell" :class="{ embedded }">
    <header class="top">
      <div class="brand">
        <svg class="logo" viewBox="0 0 64 64" aria-hidden="true">
          <!-- the former mark of sbmlsim; the current one is docs/images/brand/mark.svg -->
          <rect width="64" height="64" rx="12" fill="#12263A" />
          <path d="M17 38C17 22 26 18 36 18" fill="none" stroke="#F2A541" stroke-width="7" stroke-linecap="round" />
          <path d="M31 10L39 18L31 26" fill="none" stroke="#F2A541" stroke-width="7" stroke-linecap="round" stroke-linejoin="round" />
          <circle cx="17" cy="47" r="10" fill="#3FB8AF" />
          <circle cx="50" cy="18" r="9" fill="#3FB8AF" />
          <circle cx="48" cy="47" r="7" fill="none" stroke="#3FB8AF" stroke-width="5" />
        </svg>
        <div class="brand-text">
          <span class="brand-name">PEtab dashboard</span>
          <span class="brand-sub">sbmlsim-core in the browser</span>
        </div>
      </div>
      <div v-if="state.problem" class="current" :title="state.problem.title">
        <span class="current-title">{{ state.problem.title }}</span>
        <span class="chips">
          <span v-for="[value, label] in chips" :key="label" class="chip"><b>{{ value.toLocaleString("en") }}</b> {{ label }}</span>
        </span>
      </div>
      <div class="top-actions">
        <button v-if="state.problem" class="button quiet small" type="button" :disabled="state.busy !== null"
          :aria-pressed="state.view === 'open'" title="Open an example, a benchmark problem or your own" @click="state.view = 'open'">
          <Icon name="folder" /><span class="hide-narrow">Open another</span>
        </button>
        <a v-if="embedded" class="button quiet small" :href="`./${link}`" target="_blank" rel="noopener" title="Open in a new tab">
          <Icon name="external" /><span class="hide-narrow">New tab</span>
        </a>
        <button v-if="embedded" class="button quiet small" type="button" :title="fullscreen ? 'Leave full screen' : 'Full screen'"
          @click="toggleFullscreen">
          <Icon :name="fullscreen ? 'collapse' : 'expand'" /><span class="hide-narrow">{{ fullscreen ? "Exit" : "Full screen" }}</span>
        </button>
      </div>
    </header>

    <nav class="tabs" role="tablist" aria-label="Views">
      <button v-for="(view, k) in VIEWS" :id="`tab-${view.key}`" :key="view.key" class="tab" type="button" role="tab"
        :aria-selected="state.view === view.key" :tabindex="state.view === view.key || (landing && view.key === 'problem') ? 0 : -1"
        :disabled="!enabled[view.key]" @click="show(view.key)" @keydown="onKey($event, k)">
        {{ view.label }}
        <span v-if="RUNS[state.busy] === view.key" class="spinner tab-spinner"><span class="sr-only">running</span></span>
        <span v-else-if="view.key === 'results' && state.result" class="tab-dot" aria-hidden="true"></span>
      </button>
    </nav>

    <main class="main" :class="{ wide: state.view === 'problem' && state.problem }" role="tabpanel"
      :aria-labelledby="state.view === 'open' ? undefined : `tab-${state.view}`" :aria-label="state.view === 'open' ? 'Open a problem' : undefined">
      <div v-if="state.error" class="alert" role="alert">
        <Icon name="alert" />
        <div>
          <p class="alert-title">{{ state.error.title }}</p>
          <p class="alert-message">{{ state.error.message }}</p>
        </div>
        <button class="button quiet small" type="button" aria-label="Dismiss" @click="store.dismissError()">
          <Icon name="close" />
        </button>
      </div>
      <LandingView v-if="landing" />
      <ProblemPage v-else-if="state.view === 'problem'" :key="state.problem.title + state.problem.yaml" />
      <FitView v-else-if="state.view === 'fit' && state.problem" />
      <ResultsView v-else-if="state.view === 'results' && state.result" />
      <IdentifiabilityView v-else-if="state.view === 'identifiability' && state.problem && state.analysisSettings" />
      <SensitivityView v-else-if="state.view === 'sensitivity' && state.problem && state.analysisSettings" />
    </main>
    <AppFooter />
  </div>
</template>

<style scoped>
.shell {
  /* the height of the tabs, under which the search of a problem stays */
  --tabs-height: calc(2.75rem + 1px);
  display: flex;
  flex-direction: column;
  min-height: 100vh;
}

.top {
  display: flex;
  align-items: center;
  gap: 1.25rem;
  padding: 0.7rem 1.5rem;
  background: var(--brand);
  color: var(--brand-text);
}

:root[data-theme="dark"] .top {
  background: var(--surface-strong);
  color: var(--text);
  border-bottom: 1px solid var(--border);
}

.brand {
  display: flex;
  align-items: center;
  gap: 0.6rem;
  flex: none;
}

.logo {
  display: block;
  width: 2rem;
  height: 2rem;
  flex: none;
}

.brand-text {
  display: grid;
  line-height: 1.2;
}

.brand-name {
  font-weight: 650;
  font-size: 1rem;
}

.brand-sub {
  font-size: 0.75rem;
  opacity: 0.8;
}

.current {
  display: flex;
  align-items: center;
  gap: 0.75rem;
  min-width: 0;
  padding-left: 1.25rem;
  border-left: 1px solid rgba(255, 255, 255, 0.25);
}

:root[data-theme="dark"] .current {
  border-left-color: var(--border);
}

.current-title {
  font-weight: 600;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  min-width: 4rem;
}

.chips {
  display: flex;
  gap: 0.4rem;
  flex-wrap: nowrap;
  overflow: hidden;
}

.chip {
  padding: 0.05rem 0.55rem;
  border-radius: 999px;
  background: rgba(255, 255, 255, 0.14);
  font-size: 0.78rem;
  white-space: nowrap;
}

:root[data-theme="dark"] .chip {
  background: var(--accent-soft);
}

.chip b {
  font-weight: 650;
  font-variant-numeric: tabular-nums;
}

.top-actions {
  display: flex;
  gap: 0.25rem;
  margin-left: auto;
  flex: none;
}

.top .button.quiet {
  color: inherit;
  opacity: 0.85;
}

.top .button.quiet:hover:not(:disabled) {
  opacity: 1;
  color: inherit;
  background: rgba(255, 255, 255, 0.14);
}

.tabs {
  position: sticky;
  top: 0;
  z-index: 5;
  display: flex;
  gap: 0.25rem;
  padding: 0 1.5rem;
  border-bottom: 1px solid var(--border);
  background: var(--bg);
  overflow-x: auto;
  scrollbar-width: none;
}

.tab {
  position: relative;
  display: inline-flex;
  align-items: center;
  gap: 0.4rem;
  height: 2.75rem;
  padding: 0 0.9rem;
  border: 0;
  background: none;
  color: var(--muted);
  font-weight: 500;
  cursor: pointer;
  white-space: nowrap;
}

.tab::after {
  content: "";
  position: absolute;
  left: 0.6rem;
  right: 0.6rem;
  bottom: -1px;
  height: 2px;
  border-radius: 2px 2px 0 0;
  background: transparent;
}

.tab:hover:not(:disabled) {
  color: var(--text);
}

.tab[aria-selected="true"] {
  color: var(--accent);
}

.tab[aria-selected="true"]::after {
  background: var(--accent);
}

.tab:disabled {
  color: var(--faint);
  opacity: 0.6;
  cursor: default;
}

.tab-spinner {
  width: 0.8rem;
  height: 0.8rem;
}

.tab-dot {
  width: 0.45rem;
  height: 0.45rem;
  border-radius: 50%;
  background: var(--ok);
}

.main {
  display: grid;
  grid-template-columns: minmax(0, 1fr);
  gap: 1.25rem;
  align-content: start;
  width: 100%;
  max-width: 1400px;
  margin: 0 auto;
  padding: 1.25rem 1.5rem 2.5rem;
  flex: 1;
}

/* the page of a problem uses the whole width for its tables */
.main.wide {
  max-width: none;
}

.top .button.quiet[aria-pressed="true"] {
  opacity: 1;
  background: rgba(255, 255, 255, 0.14);
}

@media (max-width: 760px) {
  .top {
    flex-wrap: wrap;
    gap: 0.5rem 1rem;
    padding: 0.6rem 1rem;
  }

  .current {
    order: 3;
    flex-basis: 100%;
    padding-left: 0;
    border-left: 0;
    flex-wrap: wrap;
    gap: 0.4rem;
  }

  .chips {
    flex-wrap: wrap;
  }

  .tabs {
    gap: 0;
    padding: 0 0.5rem;
  }

  .tab {
    padding-inline: 0.65rem;
  }

  .main {
    padding: 1rem 0.75rem 2rem;
  }

  .hide-narrow,
  .brand-sub {
    display: none;
  }
}
</style>
