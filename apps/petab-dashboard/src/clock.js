// The time of the page, ticking every quarter of a second while something runs, for the elapsed
// time of a run as it runs.

import { onBeforeUnmount, ref } from "vue";

/** The time of `performance.now()`, renewed every quarter of a second while `running()`. */
export function useClock(running) {
  const now = ref(performance.now());
  const clock = setInterval(() => {
    if (running()) now.value = performance.now();
  }, 250);
  onBeforeUnmount(() => clearInterval(clock));
  return now;
}
