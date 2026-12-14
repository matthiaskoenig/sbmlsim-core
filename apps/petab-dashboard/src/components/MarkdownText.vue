<script setup>
// The blocks of a README (`core/markdown.js`) drawn as elements, never as HTML, with the words of
// a search marked.
import { Fragment, h } from "vue";

import { highlight } from "../core/search.js";

defineProps({
  blocks: { type: Array, required: true },
  words: { type: Array, default: () => [] },
});

const TAGS = { code: "code", strong: "strong", em: "em" };

/** A text with the words of the search in marks. */
const marked = (text, words) => highlight(text, words).map((part) => (part.match ? h("mark", part.text) : part.text));

/** The inline pieces of a block: text, code, emphasis and links, which open in a tab of their own. */
function Pieces({ pieces, words }) {
  return h(
    Fragment,
    pieces.map((piece) => {
      if (piece.kind === "link") return h("a", { href: piece.href, target: "_blank", rel: "noopener noreferrer" }, marked(piece.text, words));
      if (TAGS[piece.kind]) return h(TAGS[piece.kind], marked(piece.text, words));
      return h(Fragment, marked(piece.text, words));
    }),
  );
}
Pieces.props = ["pieces", "words"];
</script>

<template>
  <div class="markdown">
    <template v-for="(block, b) in blocks" :key="b">
      <component :is="`h${Math.min(6, block.level + 1)}`" v-if="block.type === 'heading'"><Pieces :pieces="block.inline" :words="words" /></component>
      <pre v-else-if="block.type === 'code'"><code><Pieces :pieces="[{ kind: 'text', text: block.text }]" :words="words" /></code></pre>
      <hr v-else-if="block.type === 'rule'" />
      <component :is="block.ordered ? 'ol' : 'ul'" v-else-if="block.type === 'list'">
        <li v-for="(item, i) in block.items" :key="i"><Pieces :pieces="item" :words="words" /></li>
      </component>
      <div v-else-if="block.type === 'table'" class="md-table" :class="{ pairs: !block.head.some((cell) => cell.length > 0) }">
        <table>
          <thead v-if="block.head.some((cell) => cell.length > 0)">
            <tr>
              <th v-for="(cell, c) in block.head" :key="c"><Pieces :pieces="cell" :words="words" /></th>
            </tr>
          </thead>
          <tbody>
            <tr v-for="(row, r) in block.rows" :key="r">
              <td v-for="(cell, c) in row" :key="c"><Pieces :pieces="cell" :words="words" /></td>
            </tr>
          </tbody>
        </table>
      </div>
      <blockquote v-else-if="block.type === 'quote'"><Pieces :pieces="block.inline" :words="words" /></blockquote>
      <p v-else><Pieces :pieces="block.inline" :words="words" /></p>
    </template>
  </div>
</template>

<style scoped>
.markdown {
  display: grid;
  gap: 0.7rem;
  min-width: 0;
  line-height: 1.6;
  overflow-wrap: break-word;
}

.markdown > * {
  margin: 0;
}

h2,
h3,
h4,
h5,
h6 {
  margin: 0.5rem 0 -0.2rem;
  font-size: 0.98rem;
  font-weight: 650;
}

h2 {
  font-size: 1.05rem;
}

ul,
ol {
  padding-left: 1.3rem;
}

li + li {
  margin-top: 0.2rem;
}

blockquote {
  padding: 0.1rem 0 0.1rem 0.9rem;
  border-left: 3px solid var(--border-strong);
  color: var(--muted);
}

code {
  padding: 0.05rem 0.3rem;
  border-radius: var(--radius-small);
  background: var(--surface-strong);
  font-size: 0.86em;
}

pre {
  overflow: auto;
  padding: 0.7rem 0.85rem;
  border-radius: var(--radius-small);
  background: var(--surface);
  border: 1px solid var(--border);
  font: 0.8rem/1.5 var(--mono);
}

pre code {
  padding: 0;
  background: none;
  font-size: inherit;
  white-space: pre;
}

hr {
  border: 0;
  border-top: 1px solid var(--border);
}

.md-table {
  overflow-x: auto;
  border: 1px solid var(--border);
  border-radius: var(--radius-small);
}

.md-table table {
  width: 100%;
  border-collapse: collapse;
  font-size: 0.86rem;
  line-height: 1.45;
}

.md-table th,
.md-table td {
  padding: 0.4rem 0.7rem;
  border-bottom: 1px solid var(--border);
  text-align: left;
  vertical-align: top;
}

.md-table th {
  background: var(--surface);
  font-weight: 600;
}

.md-table.pairs td:first-child {
  white-space: nowrap;
  color: var(--muted);
}

.md-table tr:last-child td {
  border-bottom: 0;
}
</style>
