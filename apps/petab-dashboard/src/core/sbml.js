// The ids of a model which the tables of a problem may name: its compartments, species,
// parameters, reactions and the rest of what an SBML document gives an id, with their kind and
// name. Read with the DOMParser of the page.

/** The elements of SBML with an id a table may name, and their kind. */
const KINDS = [
  ["compartment", "compartment"],
  ["species", "species"],
  ["parameter", "parameter"],
  ["reaction", "reaction"],
  ["speciesReference", "species reference"],
  ["functionDefinition", "function"],
  ["event", "event"],
];

/**
 * The ids of a model with their kind and name, in the order of the document.
 *
 * @param {string} sbml the text of the SBML document
 * @returns {Map<string, {kind: string, name: string}>} the ids, none for a text which is no SBML
 */
export function modelEntities(sbml) {
  const entities = new Map();
  const document = new DOMParser().parseFromString(sbml, "application/xml");
  if (document.getElementsByTagName("parsererror").length > 0) return entities;
  const model = document.getElementsByTagName("model")[0];
  if (!model) return entities;
  for (const [tag, kind] of KINDS) {
    for (const element of model.getElementsByTagName(tag)) {
      // a local parameter of a kinetic law (`listOfParameters` of a `kineticLaw` in level 2)
      // is no id of the model
      if (tag === "parameter" && element.parentElement?.parentElement?.localName !== "model") continue;
      const id = element.getAttribute("id");
      if (id && !entities.has(id)) entities.set(id, { kind, name: element.getAttribute("name") ?? "" });
    }
  }
  return entities;
}
