<script setup>
// The footer of the dashboard, as on every web app and tool of the lab: what the page is, the
// library it is built with (sbmlsim-core, linked to its documentation, and the release, linked
// to its notes), where its code is, and whose lab develops it, with a link to the website of
// the lab.

const REPOSITORY_URL = "https://github.com/matthiaskoenig/sbmlsim-core";
const DOCS_URL = "https://matthiaskoenig.github.io/sbmlsim-core/";
const LAB_URL = "https://livermetabolism.com";

/** The release of sbmlsim-core the dashboard is built with, set by `vite.config.js`. */
const version = __SBMLSIM_CORE_VERSION__;
const releaseUrl = `${REPOSITORY_URL}/releases/tag/v${version}`;
</script>

<template>
  <footer class="footer" data-testid="app-footer">
    <span class="footer-part">
      PEtab dashboard · built with
      <a :href="DOCS_URL" target="_blank" rel="noopener">sbmlsim-core</a>
      <a :href="releaseUrl" target="_blank" rel="noopener">{{ version }}</a>
      · <span class="nowrap"><a :href="REPOSITORY_URL" target="_blank" rel="noopener">GitHub</a> (MIT)</span>
    </span>
    <span class="footer-part">
      &copy; 2026 Matthias König
      · <a :href="LAB_URL" target="_blank" rel="noopener">livermetabolism.com</a>
    </span>
  </footer>
</template>

<style scoped>
.footer {
  display: flex;
  flex-wrap: wrap;
  justify-content: space-between;
  gap: 0.25rem 1.5rem;
  width: 100%;
  max-width: 1400px;
  margin: 0 auto;
  padding: 0.75rem 1.5rem 1rem;
  border-top: 1px solid var(--border);
  color: var(--muted);
  font-size: 0.78rem;
}
.footer a {
  color: inherit;
  text-decoration: underline;
  text-decoration-color: var(--border-strong);
  text-underline-offset: 2px;
}
.footer a:hover {
  color: var(--accent);
  text-decoration-color: currentColor;
}
.nowrap {
  white-space: nowrap;
}
@media (max-width: 760px) {
  .footer {
    padding: 0.75rem 0.75rem 1rem;
  }
}
</style>
