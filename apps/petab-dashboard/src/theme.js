// The colour scheme of the dashboard: the one of the documentation it is embedded in (the
// attribute `data-md-color-scheme` of its body, `slate` for dark), else the one of the system.

import { ref } from "vue";

/** The theme of the page, `light` or `dark`, for what draws in colours of its own (the figures). */
export const theme = ref("light");

/** The scheme of a page of the documentation, `null` for none or one this page cannot read. */
function parentScheme() {
  try {
    if (window.parent === window) return null;
    const scheme = window.parent.document.body?.getAttribute("data-md-color-scheme");
    if (scheme === "slate") return "dark";
    if (scheme === "default") return "light";
  } catch {
    // a parent of another origin
  }
  return null;
}

/** Sets `data-theme` of the document and keeps it with the documentation and the system. */
export function followTheme(document) {
  const media = window.matchMedia?.("(prefers-color-scheme: dark)");
  const apply = () => {
    theme.value = parentScheme() ?? (media?.matches ? "dark" : "light");
    document.documentElement.dataset.theme = theme.value;
  };
  apply();
  media?.addEventListener?.("change", apply);
  try {
    if (window.parent !== window && window.parent.document.body) {
      new window.parent.MutationObserver(apply).observe(window.parent.document.body, {
        attributes: true,
        attributeFilter: ["data-md-color-scheme"],
      });
    }
  } catch {
    // a parent of another origin: the system decides
  }
}
