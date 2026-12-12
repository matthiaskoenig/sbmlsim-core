// The search of a problem: one query over its overview and every table. A query is its words,
// matched without regard to case; a row matches where every word is in one of its cells, and a
// text is cut into the pieces which match and the ones between, which the page marks.
//
// A table is searched in the texts of its rows, which `searchIndex` lowers once per problem, so
// a query over the thousands of rows of a large problem costs a pass of `includes` per word.

/**
 * The words of a query, lowered, without repeats; none for an empty query.
 *
 * @param {string} query the text of the search field
 * @returns {string[]}
 */
export function terms(query) {
  const words = String(query ?? "")
    .toLowerCase()
    .split(/\s+/)
    .filter(Boolean);
  return [...new Set(words)];
}

/** The separator of the cells of a row in its text, which no word of a query holds. */
const SEPARATOR = "\u0000";

/**
 * The texts of the rows of the tables, lowered, which `searchTables` reads.
 *
 * @param {Record<string, {columns: string[], rows: object[]}>} tables the tables by their kind
 * @returns {Record<string, string[]>} the text of every row by the kind of its table
 */
export function searchIndex(tables) {
  return Object.fromEntries(
    Object.entries(tables)
      // the YAML is no table
      .filter(([, table]) => Array.isArray(table?.columns) && Array.isArray(table?.rows))
      .map(([table, { columns, rows }]) => [
        table,
        rows.map((row) => columns.map((column) => String(row[column] ?? "")).join(SEPARATOR).toLowerCase()),
      ]),
  );
}

/** Whether a lowered text holds every word. */
export function matches(text, words) {
  return words.every((word) => text.includes(word));
}

/**
 * The rows of every table which match the words: all of them for no words.
 *
 * @param {Record<string, string[]>} index the texts of `searchIndex`
 * @param {string[]} words the words of `terms`
 * @returns {Record<string, number[]>} the indices of the matching rows by table
 */
export function searchTables(index, words) {
  const found = {};
  for (const [table, texts] of Object.entries(index)) {
    const rows = [];
    for (let k = 0; k < texts.length; k += 1) if (words.length === 0 || matches(texts[k], words)) rows.push(k);
    found[table] = rows;
  }
  return found;
}

/**
 * A text in the pieces which match a word and the ones between, which give the text again.
 *
 * @param {string} text the text
 * @param {string[]} words the lowered words of `terms`
 * @returns {{text: string, match: boolean}[]}
 */
export function highlight(text, words) {
  const value = String(text ?? "");
  if (!value) return [];
  if (words.length === 0) return [{ text: value, match: false }];
  const lower = value.toLowerCase();
  // the ranges of every word, merged where they overlap
  const ranges = [];
  for (const word of words) {
    for (let at = lower.indexOf(word); at >= 0; at = lower.indexOf(word, at + 1)) ranges.push([at, at + word.length]);
  }
  if (ranges.length === 0) return [{ text: value, match: false }];
  ranges.sort((a, b) => a[0] - b[0] || b[1] - a[1]);
  const merged = [];
  for (const [start, end] of ranges) {
    const last = merged.at(-1);
    if (last && start <= last[1]) last[1] = Math.max(last[1], end);
    else merged.push([start, end]);
  }
  const pieces = [];
  let at = 0;
  for (const [start, end] of merged) {
    if (start > at) pieces.push({ text: value.slice(at, start), match: false });
    pieces.push({ text: value.slice(start, end), match: true });
    at = end;
  }
  if (at < value.length) pieces.push({ text: value.slice(at), match: false });
  return pieces;
}

/**
 * The number of the places where a word of the query is in a text.
 *
 * @param {string} text the text
 * @param {string[]} words the lowered words of `terms`
 */
export function countMatches(text, words) {
  return highlight(text, words).filter((piece) => piece.match).length;
}

/**
 * A function which runs `fn` once the calls to it paused for `wait` milliseconds, with the
 * arguments of the last call; `flush` runs a pending call now, `cancel` drops it.
 */
export function debounce(fn, wait) {
  let timer = null;
  let pending = null;
  const debounced = (...args) => {
    pending = args;
    clearTimeout(timer);
    timer = setTimeout(() => {
      timer = null;
      const call = pending;
      pending = null;
      fn(...call);
    }, wait);
  };
  debounced.flush = () => {
    if (timer === null) return;
    clearTimeout(timer);
    timer = null;
    const call = pending;
    pending = null;
    fn(...call);
  };
  debounced.cancel = () => {
    clearTimeout(timer);
    timer = null;
    pending = null;
  };
  return debounced;
}
