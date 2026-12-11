<script setup>
// A plot of the fit report in its card: the figure, or the note of a plot with nothing to show,
// or the message of a plot which could not be built; expanded to the full window and downloaded
// as SVG and PNG from its head.
import FigureView from "./FigureView.vue";
import Icon from "./Icon.vue";

defineProps({
  figure: { type: Object, required: true },
  wide: { type: Boolean, default: false },
});
defineEmits(["expand", "download"]);
</script>

<template>
  <article class="card plot" :class="{ wide, quiet: !figure.spec }" :data-plot="figure.key">
    <div class="card-head">
      <h3>{{ figure.title }}</h3>
      <div v-if="figure.spec" class="tools">
        <button class="button quiet small" type="button" :title="`Download ${figure.title} as SVG`"
          :aria-label="`Download ${figure.title} as SVG`" @click="$emit('download', 'svg')">
          <Icon name="download" />SVG
        </button>
        <button class="button quiet small" type="button" :title="`Download ${figure.title} as PNG`"
          :aria-label="`Download ${figure.title} as PNG`" @click="$emit('download', 'png')">
          <Icon name="download" />PNG
        </button>
        <button class="button quiet small icon-only" type="button" :title="`Expand ${figure.title} to the full window`"
          :aria-label="`Expand ${figure.title}`" @click="$emit('expand')">
          <Icon name="expand" />
        </button>
      </div>
    </div>
    <div v-if="figure.spec" class="plot-body">
      <FigureView :spec="figure.spec" :build="figure.build" layout :label="figure.title" />
    </div>
    <div v-else class="empty" :class="{ failed: figure.error }">
      <Icon :name="figure.error ? 'alert' : 'chart'" />
      <span v-if="figure.error">This plot could not be drawn: {{ figure.error }}</span>
      <span v-else>{{ figure.note }}</span>
    </div>
  </article>
</template>

<style scoped>
.plot {
  display: flex;
  flex-direction: column;
  min-width: 0;
}

.plot.wide {
  grid-column: 1 / -1;
}

.plot h3 {
  font-size: 0.9rem;
}

.card-head {
  padding-top: 0.45rem;
  padding-bottom: 0.45rem;
  min-height: 2.9rem;
}

.tools {
  display: flex;
  gap: 0.1rem;
  margin-right: -0.4rem;
}

.icon-only {
  padding-inline: 0.45rem;
}

.plot-body {
  padding: 0.75rem 0.85rem 0.6rem;
}

.plot.quiet {
  box-shadow: none;
  border-style: dashed;
  background: transparent;
}

.empty {
  flex: 1;
  align-content: center;
  padding: 2rem 1.25rem;
  font-size: 0.86rem;
  text-align: center;
}

.empty.failed,
.empty.failed .icon {
  color: var(--danger);
}
</style>
