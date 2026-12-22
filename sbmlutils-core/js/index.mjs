export class SbmlError extends Error {
  constructor(kind, message) {
    super(message);
    this.name = "SbmlError";
    this.kind = kind;
  }
}

async function compile(source) {
  if (source instanceof WebAssembly.Module) return source;
  if (source instanceof URL && source.protocol === "file:") {
    const fs = "node:fs/promises";
    source = await (await import(/* @vite-ignore */ fs)).readFile(source);
  } else if (source instanceof URL || typeof source === "string") {
    const response = await fetch(source);
    if (!response.ok) throw new Error(`Cannot load sbmlutils WASM (HTTP ${response.status})`);
    source = await response.arrayBuffer();
  }
  return WebAssembly.compile(source);
}

export async function createSbmlUtils(source = new URL("./runtime/sbmlutils-core.wasm", import.meta.url)) {
  const module = await compile(source);
  if (WebAssembly.Module.imports(module).length) throw new Error("Expected an import-free WASM module");
  const { exports: api } = await WebAssembly.instantiate(module);
  if (!(api.memory instanceof WebAssembly.Memory) ||
      !["sbml_abi_version", "sbml_request_limit", "sbml_alloc", "sbml_run", "sbml_output", "sbml_release"]
        .every(name => typeof api[name] === "function") ||
      api.sbml_abi_version() !== 1) {
    throw new Error("Unsupported sbmlutils WASM ABI");
  }

  const encoder = new TextEncoder();
  const decoder = new TextDecoder("utf-8", { fatal: true });
  const limit = api.sbml_request_limit();
  function run(request) {
    const json = JSON.stringify(request, (_, value) => {
      if (typeof value === "number" && !Number.isFinite(value)) {
        throw new TypeError("SBML input must contain finite JSON numbers");
      }
      return value;
    });
    if (!json) throw new TypeError("Expected a JSON request");
    if (json.length > limit) throw new RangeError("SBML request too large");
    const bytes = encoder.encode(json);
    if (bytes.length > limit) throw new RangeError("SBML request too large");
    const pointer = api.sbml_alloc(bytes.length) >>> 0;
    if (!pointer) throw new RangeError("Cannot allocate SBML request");
    try {
      new Uint8Array(api.memory.buffer, pointer, bytes.length).set(bytes);
      const length = api.sbml_run();
      if (!length) throw new RangeError("SBML response too large");
      // Running the engine may grow memory and detach the input view.
      const output = new Uint8Array(api.memory.buffer, api.sbml_output() >>> 0, length);
      const response = JSON.parse(decoder.decode(output));
      if (!response.ok) throw new SbmlError(response.error.kind, response.error.message);
      return response.result;
    } finally {
      api.sbml_release();
    }
  }

  return {
    run,
    build: model => run({ op: "build", model }),
    merge: models => run({ op: "merge", models }),
    inspect: xml => run({ op: "inspect", xml }),
    decodeFbcV2: xml => run({ op: "decode_fbc_v2", xml }),
    decodeDocument: xml => run({ op: "decode_document", xml }),
    decodeAnnotation: (xml, meta_id) => run({ op: "decode_annotation", xml, meta_id }),
    buildAnnotation: (annotation, meta_id, version) => run({ op: "build_annotation", annotation, meta_id, version }),
    annotationResources: xml => run({ op: "annotation_resources", xml }),
    annotationTerms: (xml, meta_id) => run({ op: "annotation_terms", xml, meta_id }),
    mathmlFormula: xml => run({ op: "mathml_formula", xml }),
    promoteLocalVariables: (xml, suffix) => run({ op: "promote_local_variables", xml, suffix }),
    flatten: (xml, sources, indent) => run({ op: "flatten", xml, sources, indent }),
    prettyXml: (xml, indent) => run({ op: "pretty_xml", xml, indent }),
    formatUnit: (factors, format) => run({ op: "format_unit", factors, format }),
    parseFactoryEquation: text => run({ op: "parse_factory_equation", text }),
    parseEquation: text => run({ op: "parse_equation", text }),
    parseUnit: text => run({ op: "parse_unit", text }),
    formulaMathML: (text, symbols) => run({ op: "formula_mathml", text, symbols }),
    decode: xml => run({ op: "decode", xml }),
    validate: (xml, sources, options) => run({ op: "validate", xml, sources, options }),
    summary: xml => run({ op: "summary", xml }),
    edit: (xml, edits) => run({ op: "edit", xml, edits }),
  };
}
