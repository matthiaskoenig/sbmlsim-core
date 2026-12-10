// The example problems of the dashboard: the folders of `examples/` with their index. A file is
// loaded when its example is opened, not with the page.

import index from "../../examples/index.json";

const loaders = import.meta.glob("../../examples/*/*.{yaml,yml,tsv,xml}", { query: "?raw", import: "default" });

/** The examples, in the order of the index: id, title, citation, note, yaml and reference. */
export const EXAMPLES = index;

/**
 * The files of an example by their names.
 *
 * @param {string} id the id of the example, its folder
 * @returns {Promise<Record<string, string>>} the texts of its files
 */
export async function exampleFiles(id) {
  const prefix = `../../examples/${id}/`;
  const entries = Object.entries(loaders).filter(([key]) => key.startsWith(prefix));
  if (entries.length === 0) throw new Error(`there is no example ${id}`);
  const texts = await Promise.all(entries.map(([, load]) => load()));
  return Object.fromEntries(entries.map(([key], k) => [key.slice(prefix.length), texts[k]]));
}
