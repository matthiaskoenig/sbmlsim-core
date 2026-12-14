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
// the lockup and the mark of sbmlsim-core, light and dark (docs/images/brand/)
import logoDark from "../../../docs/images/brand/logo-dark.svg";
import logo from "../../../docs/images/brand/logo.svg";
import markDark from "../../../docs/images/brand/mark-dark.svg";
import mark from "../../../docs/images/brand/mark.svg";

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
        <!-- the lockup of sbmlsim-core at half its size, the mark 32 px with the clear space of
             8 px the file carries; the mark alone on a narrow screen; the light drawing in the
             light theme, the dark one in the dark -->
        <img class="lockup theme-light" :src="logo" alt="sbmlsim-core" width="219" height="48" />
        <img class="lockup theme-dark" :src="logoDark" alt="sbmlsim-core" width="219" height="48" />
        <img class="mark theme-light" :src="mark" alt="sbmlsim-core" width="32" height="32" />
        <img class="mark theme-dark" :src="markDark" alt="sbmlsim-core" width="32" height="32" />
        <span class="brand-name">PEtab dashboard</span>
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
  min-height: 56px;
  padding: 12px 1.5rem;
  background: var(--bg);
  color: var(--text);
}

.brand {
  display: flex;
  align-items: center;
  flex: none;
}

/* the clear space of the lockup reaches into the padding of the header, so its mark lines up
   with the content below */
.lockup {
  display: block;
  flex: none;
  margin: -8px 0 -8px -8px;
}

.mark {
  display: none;
  flex: none;
}

/* the drawing of the other theme */
:root[data-theme="dark"] .theme-light,
:root:not([data-theme="dark"]) .theme-dark {
  display: none;
}

.brand-name {
  padding-left: 1rem;
  border-left: 1px solid var(--border);
  font-weight: 600;
  font-size: 1rem;
  line-height: 1.5rem;
  white-space: nowrap;
}

.current {
  display: flex;
  align-items: center;
  gap: 0.75rem;
  min-width: 0;
  padding-left: 1.25rem;
  border-left: 1px solid var(--border);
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
  padding: 0.05rem 0.5rem;
  border-radius: var(--radius-small);
  background: var(--surface-strong);
  color: var(--muted);
  font-size: 0.78rem;
  white-space: nowrap;
}

.chip b {
  color: var(--text);
  font-weight: 600;
  font-variant-numeric: tabular-nums;
}

.top-actions {
  display: flex;
  gap: 0.25rem;
  margin-left: auto;
  flex: none;
}

.top .button.quiet[aria-pressed="true"] {
  color: var(--text);
  background: var(--selected);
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
  background: transparent;
}

.tab:hover:not(:disabled) {
  color: var(--text);
}

/* the selected tab: ink, marked by a vermilion line */
.tab[aria-selected="true"] {
  color: var(--text);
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

@media (max-width: 760px) {
  .top {
    flex-wrap: wrap;
    gap: 0.5rem 0.75rem;
    /* whole pixels, on which the edges of the mark and of the cards fall */
    padding: 12px;
  }

  .brand {
    gap: 0.6rem;
  }

  .lockup {
    display: none;
  }

  .mark {
    display: block;
  }

  .brand-name {
    padding-left: 0;
    border-left: 0;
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
    padding: 1rem 12px 2rem;
  }

  .hide-narrow {
    display: none;
  }
}
</style>
