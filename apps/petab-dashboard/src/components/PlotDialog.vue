<script setup>
// The plot of a view expanded to the full window (Escape closes it), with its downloads, and the
// error of a download from a card of the view in place.
import { nextTick, ref, watch } from "vue";

import { usePlots } from "../plots.js";
import FigureView from "./FigureView.vue";
import Icon from "./Icon.vue";

const plots = usePlots();
const { expanded, downloadError } = plots;
const dialog = ref(null);

watch(expanded, async (figure) => {
  if (!figure) return;
  await nextTick();
  if (!dialog.value?.open) dialog.value?.showModal();
});
</script>

<template>
  <div v-if="downloadError && !expanded" class="alert" role="alert">
    <Icon name="alert" />
    <div>
      <p class="alert-title">{{ downloadError.title }}</p>
      <p class="alert-message">{{ downloadError.message }}</p>
    </div>
    <button class="button quiet small" type="button" aria-label="Dismiss" @click="downloadError = null"><Icon name="close" /></button>
  </div>

  <dialog ref="dialog" class="expanded-plot" aria-labelledby="expanded-title" @close="plots.collapse()">
    <template v-if="expanded">
      <div class="expanded-head">
        <h2 id="expanded-title">{{ expanded.title }}</h2>
        <div class="tools">
          <button class="button small" type="button" @click="plots.download(expanded, 'svg')"><Icon name="download" />SVG</button>
          <button class="button small" type="button" @click="plots.download(expanded, 'png')"><Icon name="download" />PNG</button>
          <button class="button quiet small" type="button" title="Close (Escape)" aria-label="Close" @click="dialog.close()">
            <Icon name="close" />
          </button>
        </div>
      </div>
      <div v-if="downloadError" class="alert expanded-alert" role="alert">
        <Icon name="alert" />
        <div>
          <p class="alert-title">{{ downloadError.title }}</p>
          <p class="alert-message">{{ downloadError.message }}</p>
        </div>
      </div>
      <div class="expanded-body" tabindex="-1" autofocus>
        <FigureView :spec="expanded.spec" :build="expanded.build" layout expanded :label="expanded.title" />
      </div>
    </template>
  </dialog>
</template>

<style scoped>
.expanded-plot {
  width: 100vw;
  height: 100vh;
  height: 100dvh;
  max-width: none;
  max-height: none;
  margin: 0;
  padding: 0;
  border: 0;
  background: var(--raised);
  color: var(--text);
}

.expanded-plot[open] {
  display: flex;
  flex-direction: column;
}

.expanded-plot::backdrop {
  background: rgba(10, 12, 20, 0.5);
}

.expanded-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 0.75rem;
  padding: 0.6rem 1rem;
  border-bottom: 1px solid var(--border);
}

.expanded-head h2 {
  margin: 0;
  font-size: 1rem;
  font-weight: 600;
}

.expanded-head .tools {
  display: flex;
  gap: 0.4rem;
}

.expanded-alert {
  margin: 0.75rem 1.25rem 0;
}

.expanded-body {
  flex: 1;
  min-height: 0;
  outline: none;
  padding: 1rem 1.25rem;
}
</style>
