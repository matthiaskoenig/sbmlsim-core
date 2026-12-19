import { createSbmlUtils, type Model, type ValidationReport } from "@sbmlutils/core";

const model = {
  id: "m",
  compartments: [{ id: "cell", size: 1 }],
  species: [{ id: "s", initial_amount: 1, compartment: "cell" }],
  parameters: [{ id: "k", value: 1 }],
  reactions: [{ id: "loss", reactants: [{ species: "s" }], math: "k*s" }],
} as const satisfies Model;

const sbml = await createSbmlUtils();
const xml: string = sbml.run({ op: "build", model });
const updated = sbml.edit(xml, [{ op: "set_parameter", id: "k", value: 2 }]);
const summary = sbml.run({ op: "summary", xml: updated });
if (summary.id !== model.id || sbml.inspect(updated).parameters[0]?.value !== 2) {
  throw new Error("Unexpected model after editing");
}

const decoded: Model = sbml.decode(updated);
const rebuilt = sbml.run({ op: "decode", xml: sbml.build(decoded) });
if (!rebuilt.reactions[0]?.math) throw new Error("Missing reaction math");

const extra = {
  id: "combined",
  events: [{ trigger: "gt(k, 0)", trigger_metadata: { id: "check" } }],
} satisfies Model;
const merged: string = sbml.run({ op: "merge", models: [model, extra] });
if (merged !== sbml.merge([model, extra])) throw new Error("Merge mismatch");

const report: ValidationReport = sbml.run({ op: "validate", xml: updated });
const incomplete: false = sbml.validate(updated).complete;
if (report.complete !== incomplete) throw new Error("Unexpected validation coverage");

const hierarchy = sbml.validate(xml, { "child.xml": updated }).hierarchy;
if (hierarchy?.status === "flattened") {
  const flat: ValidationReport = hierarchy.report;
  if (flat.complete) throw new Error("Unexpected complete report");
}

const extended: Model = {
  ...model,
  level3_formulas: true,
  packages: { fbc: 3 },
  extensions: { attributes: { "fbc:strict": "false" } },
  units: [{ id: "per_min", factors: sbml.parseUnit("1/min") }],
  reactions: [{ id: "loss", ...sbml.parseEquation("s ->"), math: sbml.formulaMathML("k*s") }],
};
const extendedResult: Model = sbml.decodeDocument(sbml.build(extended));
if (extendedResult.packages?.fbc !== 3) throw new Error("Missing FBC declaration");
