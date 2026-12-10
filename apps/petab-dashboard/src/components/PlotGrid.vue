<script setup>
// Plots in a grid of cards (`ReportPlot`), two per row and one on a narrow screen, each of which
// expands to the full window and downloads, through the plots of the view (`providePlots`).
import { usePlots } from "../plots.js";
import ReportPlot from "./ReportPlot.vue";

defineProps({
  // the plots, each `{ figure, wide }`: a figure `{ key, title, spec, note, error }`, a wide
  // one fills the row
  figures: { type: Array, required: true },
});

const plots = usePlots();
</script>

<template>
  <div class="report">
    <ReportPlot v-for="{ figure, wide } in figures" :key="figure.key" :figure="figure" :wide="wide"
      @expand="plots.expand(figure)" @download="(format) => plots.download(figure, format)" />
  </div>
</template>

<style scoped>
.report {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 0.9rem;
  align-items: start;
}

@media (max-width: 960px) {
  .report {
    grid-template-columns: minmax(0, 1fr);
  }
}
</style>
