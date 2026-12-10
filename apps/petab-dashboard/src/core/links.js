// The links between the tables of a PEtab v2 problem.
//
// An id in a cell, a whole cell or a name inside a formula, links to its definition: a
// measurement to its observable and its experiment, an experiment to its conditions, a name of
// a formula to its parameter, placeholder or entity of the model. The cell which defines an id
// (the `parameterId` of a parameter, the `observableId` of an observable, ...) links to every
// row which uses it instead, so an observable leads to its measurements and a parameter to every
// formula and table which names it.

/** The kinds of ids, in the order a name of a formula is looked up in. */
const LOOKUP = ["placeholder", "parameter", "observable", "experiment", "condition", "mapping", "entity"];

/** The cells which define an id: the table, its column and the kind of the id. */
const DEFINING = [
  { table: "parameters", column: "parameterId", kind: "parameter" },
  { table: "observables", column: "observableId", kind: "observable" },
  { table: "observables", column: "observablePlaceholders", kind: "placeholder" },
  { table: "observables", column: "noisePlaceholders", kind: "placeholder" },
  { table: "experiments", column: "experimentId", kind: "experiment" },
  { table: "conditions", column: "conditionId", kind: "condition" },
  { table: "mappings", column: "petabEntityId", kind: "mapping" },
  { table: "model", column: "id", kind: "entity" },
];

/** The columns whose whole cell is an id of one kind, which no other kind of the same name takes. */
const REFERENCES = {
  "measurements.observableId": "observable",
  "measurements.experimentId": "experiment",
  "experiments.conditionId": "condition",
  "mappings.modelEntityId": "entity",
};

/** The columns whose ids are first of all of one kind, else of the kind of the lookup: the target
 * of a condition is an entity of the model, which may be a parameter of PEtab as well. */
const PREFERRED = {
  "conditions.targetId": "entity",
};

/** Whether a column holds a text for a reader, whose words are no ids (`parameterName`, ...). */
function prose(column) {
  return /Name$/.test(column) || column === "name" || column === "datasetId" || column === "replicateId";
}

/** The tables of a problem, in the order the explorer shows them. */
export const TABLES = ["measurements", "observables", "parameters", "experiments", "conditions", "mappings", "model"];

const TOKEN = /(\d+\.?\d*(?:[eE][+-]?\d+)?|\.\d+(?:[eE][+-]?\d+)?)|([A-Za-z_][A-Za-z0-9_]*)/g;

/**
 * The text of a cell as identifiers and the text between them; a number (`2.5e-3`) is no
 * identifier.
 *
 * @param {string} text the text of a cell
 * @returns {{text: string, id: boolean}[]} the pieces, which give the text again
 */
export function tokens(text) {
  const pieces = [];
  let plain = "";
  let last = 0;
  for (const match of text.matchAll(TOKEN)) {
    plain += text.slice(last, match.index);
    last = match.index + match[0].length;
    if (match[2] === undefined) {
      plain += match[0];
      continue;
    }
    if (plain) pieces.push({ text: plain, id: false });
    plain = "";
    pieces.push({ text: match[0], id: true });
  }
  plain += text.slice(last);
  if (plain) pieces.push({ text: plain, id: false });
  return pieces;
}

/** The ids of a cell of a list column, separated by semicolons. */
function listed(value) {
  return String(value ?? "")
    .split(";")
    .map((id) => id.trim())
    .filter(Boolean);
}

/** The rows of the entities of the model as a table: `id`, `kind` and `name`. */
export function modelTable(entities) {
  const rows = [...entities.entries()].map(([id, entity]) =>
    typeof entity === "string" ? { id, kind: entity, name: "" } : { id, kind: entity.kind, name: entity.name ?? "" },
  );
  return { columns: ["id", "kind", "name"], rows };
}

/**
 * The index of the ids of a problem.
 *
 * @param {object} tables the tables of `problem.tables` (`{ columns, rows }` by kind)
 * @param {Map<string, string|{kind: string, name?: string}>} entities the ids of the model and
 *   their kind (species, parameter, compartment, reaction, ...)
 * @returns {object} the index, which `cellSegments` and `resolve` read
 */
export function buildIndex(tables, entities = new Map()) {
  const all = { ...tables, model: modelTable(entities) };
  // the rows which define every id, by its kind
  const definitions = Object.fromEntries(LOOKUP.map((kind) => [kind, new Map()]));
  for (const { table, column, kind } of DEFINING) {
    for (const [k, row] of (all[table]?.rows ?? []).entries()) {
      for (const id of listed(row[column])) {
        const rows = definitions[kind].get(id) ?? [];
        rows.push(k);
        definitions[kind].set(id, rows);
      }
    }
  }
  const defining = new Set(DEFINING.map(({ table, column }) => `${table}.${column}`));
  // every identifier of every cell which does not define it: the rows which use a name
  const uses = new Map();
  for (const table of TABLES) {
    for (const [k, row] of (all[table]?.rows ?? []).entries()) {
      for (const [column, value] of Object.entries(row)) {
        if (defining.has(`${table}.${column}`) || prose(column) || !value) continue;
        for (const piece of tokens(String(value))) {
          if (!piece.id) continue;
          const at = uses.get(piece.text) ?? new Map();
          const rows = at.get(table) ?? new Set();
          rows.add(k);
          at.set(table, rows);
          uses.set(piece.text, at);
        }
      }
    }
  }
  return { tables: all, definitions, defining, uses };
}

/** The kind of a name in a cell which does not define it, `null` for a name of no id. */
function kindOf(index, table, column, name) {
  const only = REFERENCES[`${table}.${column}`];
  if (only !== undefined) return index.definitions[only].has(name) ? only : null;
  const preferred = PREFERRED[`${table}.${column}`];
  if (preferred !== undefined && index.definitions[preferred].has(name)) return preferred;
  return LOOKUP.find((kind) => index.definitions[kind].has(name)) ?? null;
}

/**
 * The text of a cell in pieces, each linked piece with its target: the definition of a name, or
 * for a cell which defines it the rows which use it.
 *
 * @param {object} index the index of `buildIndex`
 * @param {string} table the kind of the table
 * @param {string} column the column of the cell
 * @param {string} value the text of the cell
 * @returns {{text: string, target?: {kind: string, id: string, view: "definition"|"uses"}}[]}
 */
export function cellSegments(index, table, column, value) {
  const text = String(value ?? "");
  if (!text) return [];
  if (prose(column)) return [{ text }];
  const defines = DEFINING.find((entry) => entry.table === table && entry.column === column);
  return tokens(text).map((piece) => {
    if (!piece.id) return { text: piece.text };
    if (defines && index.definitions[defines.kind].has(piece.text)) {
      return { text: piece.text, target: { kind: defines.kind, id: piece.text, view: "uses" } };
    }
    const kind = kindOf(index, table, column, piece.text);
    return kind === null ? { text: piece.text } : { text: piece.text, target: { kind, id: piece.text, view: "definition" } };
  });
}

/** The name of a kind of id for a reader. */
export const KIND_NAMES = {
  placeholder: "placeholder",
  parameter: "parameter",
  observable: "observable",
  experiment: "experiment",
  condition: "condition",
  mapping: "mapping",
  entity: "model entity",
};

/**
 * Where a link goes: the rows of the table which define the id (`{ table, rows }`), or the rows
 * of every table which use it (`{ groups: [{ table, rows }] }`, in the order of `TABLES`).
 *
 * @param {object} index the index of `buildIndex`
 * @param {{kind: string, id: string, view: "definition"|"uses"}} target the target of a link
 * @returns {{title: string, table?: string, rows?: number[], groups?: {table: string, rows: number[]}[]}}
 */
export function resolve(index, { kind, id, view }) {
  if (view === "uses") {
    const at = index.uses.get(id) ?? new Map();
    const groups = TABLES.filter((table) => at.has(table)).map((table) => ({
      table,
      rows: [...at.get(table)].sort((a, b) => a - b),
    }));
    return { title: `Uses of the ${KIND_NAMES[kind]} ${id}`, groups };
  }
  const rows = index.definitions[kind]?.get(id) ?? [];
  const { table } = DEFINING.find((entry) => entry.kind === kind);
  return { title: `The ${KIND_NAMES[kind]} ${id}`, table, rows: [...rows] };
}
