// The README of a problem as blocks a page draws without HTML: headings, paragraphs, lists,
// quotes, code, tables and rules, their text as pieces of plain text, code, emphasis and links.
// No HTML of the text is ever drawn as HTML, so a README of an upload draws as text, and every
// piece of text is one the search can mark.

/**
 * The inline pieces of a line: `text`, `code`, `strong`, `em` and `link` (with its `href`, only
 * one of http, https or mailto; any other link is its text).
 *
 * @param {string} text the text of a block
 * @returns {{kind: string, text: string, href?: string}[]}
 */
export function inline(text) {
  const pieces = [];
  const push = (kind, value, href) => {
    if (!value) return;
    const last = pieces.at(-1);
    if (kind === "text" && last?.kind === "text") last.text += value;
    else pieces.push(href ? { kind, text: value, href } : { kind, text: value });
  };
  const pattern =
    /(`+)([\s\S]*?[^`])\1(?!`)|\[([^\]]+)\]\(([^)\s]+)(?:\s+"[^"]*")?\)|<((?:https?:\/\/|mailto:)[^>\s]+)>|(https?:\/\/[^\s<>()]+[^\s<>().,;:!?'"])|\*\*([^*]+)\*\*|__([^_]+)__|(?<![\w*])\*([^*\s][^*]*?)\*(?![\w*])|(?<![\w_])_([^_\s][^_]*?)_(?![\w_])/g;
  let at = 0;
  for (const match of text.matchAll(pattern)) {
    push("text", text.slice(at, match.index));
    at = match.index + match[0].length;
    const [, , code, label, url, auto, bare, strong, strong2, em, em2] = match;
    if (code !== undefined) push("code", code.trim() || code);
    else if (label !== undefined) {
      if (/^(https?:|mailto:)/i.test(url)) push("link", label.replace(/`/g, ""), url);
      else push("text", label.replace(/`/g, ""));
    } else if (auto !== undefined) push("link", auto, auto);
    else if (bare !== undefined) push("link", bare, bare);
    else if (strong !== undefined || strong2 !== undefined) push("strong", strong ?? strong2);
    else push("em", em ?? em2);
  }
  push("text", text.slice(at));
  return pieces;
}

const FENCE = /^\s*(```|~~~)/;
const HEADING = /^(#{1,6})\s+(.*?)\s*#*\s*$/;
const BULLET = /^\s*[-*+]\s+(.*)$/;
const NUMBERED = /^\s*\d+[.)]\s+(.*)$/;
const QUOTE = /^\s*>\s?(.*)$/;
const RULE = /^\s*([-*_])(\s*\1){2,}\s*$/;
const ROW = /^\s*\|.*\|\s*$/;
const DIVIDER = /^\s*\|?(\s*:?-+:?\s*\|)+\s*(:?-+:?\s*)?\|?\s*$/;

/** The cells of a row of a table of GitHub. */
function cells(line) {
  return line
    .trim()
    .replace(/^\||\|$/g, "")
    .split(/(?<!\\)\|/)
    .map((cell) => cell.trim().replace(/\\\|/g, "|"));
}

/** Whether a line starts a block of its own, which ends a paragraph. */
function starts(line, next) {
  return FENCE.test(line) || HEADING.test(line) || BULLET.test(line) || NUMBERED.test(line) || QUOTE.test(line) ||
    RULE.test(line) || (ROW.test(line) && DIVIDER.test(next ?? ""));
}

/**
 * The blocks of a text of markdown.
 *
 * @param {string} source the markdown
 * @returns {object[]} `{type: "heading", level, inline}`, `{type: "paragraph", inline}`,
 *   `{type: "list", ordered, items: inline[]}`, `{type: "quote", inline}`,
 *   `{type: "code", text}`, `{type: "table", head: inline[], rows: inline[][]}`, `{type: "rule"}`
 */
export function markdown(source) {
  const lines = String(source ?? "").replace(/\r\n?/g, "\n").split("\n");
  const blocks = [];
  let k = 0;
  while (k < lines.length) {
    const line = lines[k];
    if (!line.trim()) {
      k += 1;
      continue;
    }
    const fence = line.match(FENCE);
    if (fence) {
      const body = [];
      k += 1;
      while (k < lines.length && !lines[k].trim().startsWith(fence[1])) body.push(lines[k++]);
      k += 1;
      blocks.push({ type: "code", text: body.join("\n") });
      continue;
    }
    if (/^( {4}|\t)/.test(line)) {
      const body = [];
      while (k < lines.length && (/^( {4}|\t)/.test(lines[k]) || (!lines[k].trim() && /^( {4}|\t)/.test(lines[k + 1] ?? "")))) {
        body.push(lines[k++].replace(/^( {4}|\t)/, ""));
      }
      blocks.push({ type: "code", text: body.join("\n") });
      continue;
    }
    const heading = line.match(HEADING);
    if (heading) {
      blocks.push({ type: "heading", level: heading[1].length, inline: inline(heading[2]) });
      k += 1;
      continue;
    }
    if (RULE.test(line)) {
      blocks.push({ type: "rule" });
      k += 1;
      continue;
    }
    if (ROW.test(line) && DIVIDER.test(lines[k + 1] ?? "")) {
      const head = cells(line);
      const rows = [];
      k += 2;
      while (k < lines.length && ROW.test(lines[k])) rows.push(cells(lines[k++]));
      const width = head.length;
      blocks.push({
        type: "table",
        head: head.map(inline),
        rows: rows.map((row) => Array.from({ length: width }, (_, c) => inline(row[c] ?? ""))),
      });
      continue;
    }
    const ordered = NUMBERED.test(line);
    if (ordered || BULLET.test(line)) {
      const marker = ordered ? NUMBERED : BULLET;
      const items = [];
      while (k < lines.length && lines[k].trim()) {
        const item = lines[k].match(marker);
        if (item) items.push(item[1]);
        else if (BULLET.test(lines[k]) || NUMBERED.test(lines[k])) items.push(lines[k].replace(/^\s*([-*+]|\d+[.)])\s+/, ""));
        else items[items.length - 1] += ` ${lines[k].trim()}`;
        k += 1;
      }
      blocks.push({ type: "list", ordered, items: items.map(inline) });
      continue;
    }
    if (QUOTE.test(line)) {
      const body = [];
      while (k < lines.length && QUOTE.test(lines[k])) body.push(lines[k++].match(QUOTE)[1]);
      blocks.push({ type: "quote", inline: inline(body.join(" ").trim()) });
      continue;
    }
    const body = [line.trim()];
    k += 1;
    while (k < lines.length && lines[k].trim() && !starts(lines[k], lines[k + 1])) body.push(lines[k++].trim());
    blocks.push({ type: "paragraph", inline: inline(body.join(" ")) });
  }
  return blocks;
}

/** The plain text of the blocks, which the search counts its matches in. */
export function plainText(blocks) {
  const text = (pieces) => pieces.map((piece) => piece.text).join("");
  return blocks
    .map((block) => {
      if (block.type === "code") return block.text;
      if (block.type === "list") return block.items.map(text).join("\n");
      if (block.type === "table") return [block.head, ...block.rows].map((row) => row.map(text).join(" ")).join("\n");
      if (block.type === "rule") return "";
      return text(block.inline);
    })
    .join("\n");
}
