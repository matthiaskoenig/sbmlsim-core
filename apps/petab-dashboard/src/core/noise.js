// The noise parameters of a problem and the standardized residuals of a point.
//
// A noise parameter is a parameter of the parameter table which only the noise uses: the noise
// formulas of the observables and the noise parameters of the measurements, and neither an
// observable, a condition, a mapping nor the model. The extension of sbmlsim gives the error
// model of its parameters (`sbmlsim.fit.error_model`): the group and the role of every noise
// parameter (`parameters`) and the error model of every fit mapping (`observables`), whose
// parameter it is whatever its use. The standardized residual of a measurement is
// `(y - f) / sigma` with the sigma of the evaluation, the estimated noise parameters at the
// point included, of the natural logarithms for a log-normal or log-laplace noise, as PEtab and
// the plots of `sbmlsim-fitplots` take it.

/** The roles of the parameters of an error model of sbmlsim, by their letter. */
export const ROLES = {
  a: "additive SD",
  b: "proportional SD",
  s: "SD of the logarithm",
};

/** The ids of a formula or a cell: its words which are no numbers. */
function identifiers(text) {
  return String(text ?? "").match(/(?<![\w.])[A-Za-z_]\w*/g) ?? [];
}

/** The ids of the noise parameters of a measurement, split at `;`. */
function cellIds(text) {
  return String(text ?? "")
    .split(";")
    .flatMap(identifiers);
}

/** The extension of sbmlsim of a problem: its `parameters` and its `observables`, empty without. */
function extensionOf(tables) {
  const extension = tables.yaml?.extensions?.sbmlsim ?? {};
  return { parameters: extension.parameters ?? {}, observables: extension.observables ?? {} };
}

/**
 * The noise parameters of a problem, in the order of its parameter table: each its `id`, its
 * error `group`, `role` (`a`, `b` or `s`, see `ROLES`) and `kind` (`additive`, `proportional`,
 * `combined` or `log`) where the extension of sbmlsim gives them, else `null`, and the
 * `observables` whose noise it is.
 *
 * @param {object} tables the tables of the problem (`problem.tables`), with the YAML as `yaml`
 * @param {Map<string, object>} [entities] the ids of the models, which are no noise parameters
 * @returns {Map<string, {id: string, group: string|null, role: string|null, kind: string|null,
 *   observables: string[]}>}
 */
export function noiseParameters(tables, entities = new Map()) {
  const ids = new Set((tables.parameters?.rows ?? []).map(({ parameterId }) => parameterId).filter(Boolean));
  const noise = new Map();
  const other = new Set();
  const usedBy = (id, observable) => {
    if (!ids.has(id)) return;
    if (!noise.has(id)) noise.set(id, new Set());
    if (observable) noise.get(id).add(observable);
  };
  for (const row of tables.observables?.rows ?? []) {
    for (const id of identifiers(row.noiseFormula)) usedBy(id, row.observableId);
    for (const id of identifiers(row.observableFormula)) other.add(id);
  }
  for (const row of tables.measurements?.rows ?? []) {
    for (const id of cellIds(row.noiseParameters)) usedBy(id, row.observableId);
    for (const id of cellIds(row.observableParameters)) other.add(id);
  }
  for (const row of tables.conditions?.rows ?? []) {
    for (const id of [...identifiers(row.targetId), ...identifiers(row.targetValue)]) other.add(id);
  }
  for (const row of tables.mappings?.rows ?? []) {
    for (const id of [...identifiers(row.petabEntityId), ...identifiers(row.modelEntityId)]) other.add(id);
  }

  const extension = extensionOf(tables);
  // the kinds of the error models of the observables, by the observable
  const kinds = new Map();
  for (const mapping of Object.values(extension.observables)) {
    const kind = mapping?.error_model?.kind;
    if (mapping?.observable && kind) kinds.set(mapping.observable, kind);
  }

  const parameters = new Map();
  for (const id of ids) {
    const { group = null, role = null } = extension.parameters[id] ?? {};
    const used = noise.has(id) && !other.has(id) && !entities.has(id);
    if (!used && !role) continue;
    const observables = [...(noise.get(id) ?? [])];
    const kindsOf = [...new Set(observables.map((observable) => kinds.get(observable)).filter(Boolean))];
    parameters.set(id, {
      id,
      group: group ?? null,
      role: role ?? null,
      kind: kindsOf.length > 0 ? kindsOf.join(", ") : null,
      observables,
    });
  }
  return parameters;
}

/** The label of a group of noise parameters: their groups, or their ids without. */
function groupLabel(ids, noise) {
  return [...new Set(ids.map((id) => noise.get(id).group ?? id))].sort().join(", ");
}

/** The noise parameters of every observable, in the order of its noise formula. */
function observableNoise(tables, noise) {
  const of = new Map();
  for (const row of tables.observables?.rows ?? []) {
    of.set(row.observableId, identifiers(row.noiseFormula).filter((id) => noise.has(id)));
  }
  return of;
}

/** The noise parameters of every measurement: of the noise of its observable and its own. */
function measurementNoise(tables, noise) {
  const of = observableNoise(tables, noise);
  return (tables.measurements?.rows ?? []).map((row) => [
    ...new Set([...(of.get(row.observableId) ?? []), ...cellIds(row.noiseParameters).filter((id) => noise.has(id))]),
  ]);
}

/**
 * The error group of every measurement: the groups of the noise parameters of its noise (their
 * ids without a group), `null` for a measurement whose noise estimates nothing.
 *
 * @param {object} tables the tables of the problem
 * @param {Map<string, object>} noise its noise parameters (`noiseParameters`)
 * @returns {(string|null)[]} in the order of the measurement table
 */
export function measurementGroups(tables, noise) {
  return measurementNoise(tables, noise).map((ids) => (ids.length > 0 ? groupLabel(ids, noise) : null));
}

/** The noise distribution of every measurement: its own, else the one of its observable, else normal. */
export function noiseDistributions(measurements, observables) {
  const of = new Map((observables ?? []).map((row) => [row.observableId, (row.noiseDistribution ?? "").trim()]));
  return measurements.map((row) => (row.noiseDistribution ?? "").trim() || of.get(row.observableId) || "normal");
}

/** Whether a noise is of the logarithm of the value. */
const logarithmic = (distribution) => distribution === "log-normal" || distribution === "log-laplace";

/**
 * The standardized residuals of a point: `(y - f) / sigma` of every measurement, with `f` the
 * simulated value and `sigma` the standard deviation of its noise at the point
 * (`evaluate(x).sigma`, the estimated noise parameters included); `(ln y - ln f) / sigma` for a
 * log-normal or log-laplace noise, whose sigma is the one of the logarithm. NaN where the
 * simulation failed, the sigma is not positive or a logarithm is not defined.
 *
 * @param {object} options
 * @param {object[]} options.measurements the rows of the measurement table
 * @param {ArrayLike<number>} options.simulated the simulated value of every measurement
 * @param {ArrayLike<number>} options.sigma the sigma of every measurement
 * @param {object[]} [options.observables] the rows of the observable table, for the distributions
 * @returns {number[]}
 */
export function standardizedResiduals({ measurements, simulated, sigma, observables = [] }) {
  const n = measurements.length;
  if (simulated.length !== n) throw new RangeError(`${n} measurements and ${simulated.length} simulated values`);
  if (sigma.length !== n) throw new RangeError(`${n} measurements and ${sigma.length} sigmas`);
  const distributions = noiseDistributions(measurements, observables);
  return measurements.map((row, k) => {
    const y = Number(row.measurement);
    const f = simulated[k];
    const s = sigma[k];
    if (!(s > 0) || !Number.isFinite(s) || !Number.isFinite(f) || !Number.isFinite(y)) return Number.NaN;
    if (!logarithmic(distributions[k])) return (y - f) / s;
    if (!(y > 0) || !(f > 0)) return Number.NaN;
    return (Math.log(y) - Math.log(f)) / s;
  });
}

/**
 * The error groups of a point: every group of noise parameters (`measurementGroups`) in the
 * order of its first measurement, with its `kind` (of the extension, else `null`), the noise
 * `distribution` of its measurements, its `parameters` with their `role` and their `value` at
 * the point, the number of its `observables`, and of its standardized residuals the number `n`
 * which are finite, their `mean` and their root mean square `rms`, which is near 1 where the
 * noise fits the scatter of the data.
 *
 * @param {object} options
 * @param {object} options.tables the tables of the problem
 * @param {Map<string, object>} options.noise its noise parameters (`noiseParameters`)
 * @param {{simulated: ArrayLike<number>, sigma: ArrayLike<number>}} options.evaluation the
 *   evaluation of the point
 * @param {Map<string, number>} options.values the values of the parameters at the point
 * @returns {{group: string, kind: string|null, distribution: string, parameters: {id: string,
 *   role: string|null, value: number|null}[], observables: number, n: number, mean: number,
 *   rms: number}[]}
 */
export function noiseGroups({ tables, noise, evaluation, values }) {
  if (noise.size === 0) return [];
  const measurements = tables.measurements?.rows ?? [];
  const observables = tables.observables?.rows ?? [];
  const residuals = standardizedResiduals({ measurements, simulated: evaluation.simulated, sigma: evaluation.sigma, observables });
  const distributions = noiseDistributions(measurements, observables);
  const ids = measurementNoise(tables, noise);
  const groups = new Map();
  measurements.forEach((row, k) => {
    if (ids[k].length === 0) return;
    const label = groupLabel(ids[k], noise);
    if (!groups.has(label)) groups.set(label, { ids: new Set(), observables: new Set(), distributions: new Set(), residuals: [] });
    const group = groups.get(label);
    for (const id of ids[k]) group.ids.add(id);
    group.observables.add(row.observableId);
    group.distributions.add(distributions[k]);
    if (Number.isFinite(residuals[k])) group.residuals.push(residuals[k]);
  });
  return [...groups].map(([label, group]) => {
    const parameters = [...group.ids].map((id) => ({ id, role: noise.get(id).role, value: values.get(id) ?? null }));
    const kinds = [...new Set(parameters.map(({ id }) => noise.get(id).kind).filter(Boolean))];
    const r = group.residuals;
    const n = r.length;
    return {
      group: label,
      kind: kinds.length > 0 ? kinds.join(", ") : null,
      distribution: [...group.distributions].join(", "),
      parameters,
      observables: group.observables.size,
      n,
      mean: n > 0 ? r.reduce((sum, value) => sum + value, 0) / n : Number.NaN,
      rms: n > 0 ? Math.sqrt(r.reduce((sum, value) => sum + value * value, 0) / n) : Number.NaN,
    };
  });
}
