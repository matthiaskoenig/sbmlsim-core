export interface CvTerm {
  qualifier: string;
  resources: readonly string[];
  resource_notes?: readonly string[];
}
export interface AnnotationResource {
  id: string;
  object: string;
  name: string;
  resource: string;
}
export interface Annotation {
  cv_terms?: readonly CvTerm[];
  key_value_pairs?: readonly { key: string; value: string; uri?: string | null }[];
  history?: {
    creators: readonly { family_name?: string; given_name?: string; email?: string; organization?: string }[];
    created?: string | null;
    modified?: readonly string[];
  };
  extra?: string;
}

export interface PackageElement {
  tag: string;
  text?: string;
  attributes?: Readonly<Record<string, string>>;
  children?: readonly PackageElement[];
  math?: string;
  notes?: string;
  annotation?: string;
  cv_terms?: readonly CvTerm[];
}

export interface Extensions extends Omit<PackageElement, "tag" | "math" | "text"> {
  lists?: Readonly<Record<string, Metadata>>;
}

export interface Metadata {
  extensions?: Extensions;
  id?: string;
  name?: string;
  meta_id?: string;
  sbo_term?: number;
}

interface Named extends Metadata {
  id: string;
}

export type SbmlNumber = number | "INF" | "-INF" | "NaN";

export interface Parameter extends Named {
  value?: SbmlNumber;
  units?: string;
  constant?: boolean;
}

export interface Compartment extends Named {
  size?: SbmlNumber;
  spatial_dimensions?: number;
  units?: string;
  constant?: boolean;
}

export interface Species extends Named {
  compartment: string;
  initial_amount?: SbmlNumber;
  initial_concentration?: SbmlNumber;
  substance_units?: string;
  conversion_factor?: string;
  constant?: boolean;
  boundary_condition?: boolean;
  has_only_substance_units?: boolean;
}

interface Modifier extends Metadata {
  species: string;
}

interface Reference extends Modifier {
  stoichiometry?: number | null;
  constant?: boolean;
}

export interface ParsedEquation {
  reversible: boolean;
  reactants: Reference[];
  products: Reference[];
  modifiers: Modifier[];
}

export interface Reaction extends Named {
  fast?: boolean;
  empty_kinetic_law?: boolean;
  equation?: string;
  compartment?: string;
  reversible?: boolean;
  reactants?: readonly Reference[];
  products?: readonly Reference[];
  modifiers?: readonly Modifier[];
  math?: string;
  kinetic_law_metadata?: Metadata;
  local_parameters?: readonly Omit<Parameter, "constant">[];
}

export interface Event extends Metadata {
  trigger_metadata?: Metadata;
  delay_metadata?: Metadata;
  priority_metadata?: Metadata;
  trigger?: string;
  empty_math?: readonly ("trigger" | "delay" | "priority")[];
  initial_value?: boolean;
  persistent?: boolean;
  use_values_from_trigger_time?: boolean;
  delay?: string;
  priority?: string;
  assignments?: readonly (Metadata & { variable: string; math?: string })[];
}

export interface UnitFactor { metadata?: Metadata; kind: string; exponent?: number; scale?: number; multiplier?: number }

export interface UnitDefinition extends Named {
  factors?: readonly UnitFactor[];
  expression?: string;
}

export type Rule = Metadata & (
  | { kind: "assignment" | "rate"; variable: string; math?: string }
  | { kind: "algebraic"; math?: string }
);

export interface Model extends Metadata {
  version?: 1 | 2;
  packages?: { comp?: 1; groups?: 1; distrib?: 1; fbc?: 1 | 2 | 3; layout?: 1;
    render?: 1; spatial?: 1; multi?: 1; qual?: 1; l3v2extendedmath?: 1 };
  qual_optional?: boolean;
  document?: Metadata;
  level3_formulas?: boolean;
  document_notes?: string;
  time_units?: string;
  length_units?: string;
  area_units?: string;
  volume_units?: string;
  extent_units?: string;
  substance_units?: string;
  conversion_factor?: string;
  units?: readonly UnitDefinition[];
  compartments?: readonly Compartment[];
  species?: readonly Species[];
  parameters?: readonly Parameter[];
  functions?: readonly (Named & { arguments?: readonly string[]; math?: string })[];
  assignments?: readonly (Metadata & { symbol: string; math?: string })[];
  rules?: readonly Rule[];
  constraints?: readonly (Metadata & { math?: string; message?: string })[];
  reactions?: readonly Reaction[];
  events?: readonly Event[];
}

export type DecodedModel = Model & Required<Pick<Model,
  "version" | "units" | "compartments" | "species" | "parameters" | "functions" |
  "assignments" | "rules" | "constraints" | "reactions" | "events"
>>;

export type Edit =
  | { op: "set_parameter"; id: string; value: number }
  | { op: "add_parameter"; id: string; value: number; units?: string; constant?: boolean }
  | { op: "set_compartment"; id: string; size: number }
  | { op: "set_species"; id: string; initial_amount: number; initial_concentration?: never }
  | { op: "set_species"; id: string; initial_concentration: number; initial_amount?: never }
  | { op: "set_name"; id: string; name: string }
  | { op: "set_units"; id: string; units: string };

export interface ValidationOptions {
  specification?: boolean;
  internal_consistency?: boolean;
  general_consistency?: boolean;
  identifier_consistency?: boolean;
  mathml_consistency?: boolean;
  units_consistency?: boolean;
  sbo_consistency?: boolean;
  overdetermined_model?: boolean;
  modeling_practice?: boolean;
  comp_flat_model?: boolean;
}

export interface ValidationFinding {
  package?: "comp" | "distrib" | "fbc" | "groups" | "layout" | "l3v2extendedmath"
    | "multi" | "qual" | "render" | "spatial";
  code: number;
  severity: "error" | "warning";
  line: number;
  column: number;
  element: string;
  id: string | null;
  message: string;
}

/** Partial checks only. Use libSBML for a full validation verdict. */
export interface ValidationReport {
  profile: "sbml-core/1" | "sbml-specification/1";
  complete: false;
  findings: ValidationFinding[];
  skipped: string[];
  truncated: boolean;
  hierarchy?:
    | { status: "flattened"; report: ValidationReport }
    | { status: "unresolved"; source: string }
    | { status: "failed"; message: string };
}

export type Request = { contract?: "sbmlutils/1" } & (
  | { op: "build"; model: Model }
  | { op: "merge"; models: readonly Model[] }
  | { op: "edit"; xml: string; edits: readonly Edit[] }
  | { op: "inspect"; xml: string }
  | { op: "decode" | "decode_document" | "decode_fbc_v2"; xml: string }
  | { op: "format_unit"; factors: readonly UnitFactor[]; format?: "str" | "latex" }
  | { op: "parse_equation" | "parse_factory_equation" | "parse_unit"; text: string }
  | { op: "formula_mathml"; text: string; symbols?: readonly string[] }
  | { op: "mathml_formula"; xml: string }
  | { op: "decode_annotation"; xml: string; meta_id?: string }
  | { op: "build_annotation"; annotation: Annotation; meta_id?: string; version?: 1 | 2 }
  | { op: "annotation_resources"; xml: string }
  | { op: "annotation_terms"; xml: string; meta_id: string }
  | { op: "promote_local_variables"; xml: string; suffix?: string }
  | { op: "flatten"; xml: string; sources?: Readonly<Record<string, string>>; indent?: number }
  | { op: "pretty_xml"; xml: string; indent?: number }
  | { op: "validate"; xml: string; sources?: Readonly<Record<string, string>>; options?: ValidationOptions }
  | { op: "summary"; xml: string }
);

export type Result<T extends Request> = T extends { op: "summary" } ? Summary :
  T extends { op: "validate" } ? ValidationReport :
  T extends { op: "decode" | "decode_document" | "decode_fbc_v2" } ? DecodedModel :
  T extends { op: "parse_equation" | "parse_factory_equation" } ? ParsedEquation :
  T extends { op: "parse_unit" } ? UnitFactor[] :
  T extends { op: "decode_annotation" } ? Annotation :
  T extends { op: "annotation_resources" } ? readonly AnnotationResource[] :
  T extends { op: "annotation_terms" } ? NonNullable<Extensions["cv_terms"]> :
  T extends { op: "inspect" } ? Inspection : string;

export interface SbmlUtils {
  build(model: Model): string;
  merge(models: readonly Model[]): string;
  edit(xml: string, edits: readonly Edit[]): string;
  inspect(xml: string): Inspection;
  decode(xml: string): DecodedModel;
  decodeFbcV2(xml: string): DecodedModel;
  decodeDocument(xml: string): DecodedModel;
  decodeAnnotation(xml: string, meta_id?: string): Annotation;
  buildAnnotation(annotation: Annotation, meta_id?: string, version?: 1 | 2): string;
  annotationResources(xml: string): readonly AnnotationResource[];
  annotationTerms(xml: string, meta_id: string): NonNullable<Extensions["cv_terms"]>;
  mathmlFormula(xml: string): string;
  promoteLocalVariables(xml: string, suffix?: string): string;
  flatten(xml: string, sources?: Readonly<Record<string, string>>, indent?: number): string;
  prettyXml(xml: string, indent?: number): string;
  formatUnit(factors: readonly UnitFactor[], format?: "str" | "latex"): string;
  parseFactoryEquation(text: string): ParsedEquation;
  parseEquation(text: string): ParsedEquation;
  parseUnit(text: string): UnitFactor[];
  formulaMathML(text: string, symbols?: readonly string[]): string;
  validate(xml: string, sources?: Readonly<Record<string, string>>, options?: ValidationOptions): ValidationReport;
  summary(xml: string): Summary;
  run<T extends Request>(request: T): Result<T>;
}

export type ErrorKind = "request" | "unsupported" | "invalid" | "limit";

export class SbmlError extends Error {
  constructor(kind: ErrorKind, message: string);
  readonly kind: ErrorKind;
}

export function createSbmlUtils(source?: WebAssembly.Module | BufferSource | URL | string): Promise<SbmlUtils>;

interface DocumentInfo {
  level: number;
  version: number;
  packages: { name: string; prefix: string; version: number; required: boolean }[];
}

interface InspectedElement {
  id: string | null;
  name?: string;
  meta_id?: string;
  sbo_term?: string;
  notes?: string;
  annotation?: string;
  cv_terms?: readonly CvTerm[];
  package_attributes?: { namespace: string | null; name: string; value: string }[];
}

type Scalar = SbmlNumber | null;
type Inspected<T> = InspectedElement & {
  [K in Exclude<keyof T, keyof Named>]-?: Required<T>[K] extends number ? Scalar : Required<T>[K] | null;
};
type MathElement = InspectedElement & { math: string | null };

export interface InspectedModel extends InspectedElement {
  time_units: string | null;
  length_units: string | null;
  area_units: string | null;
  volume_units: string | null;
  extent_units: string | null;
  substance_units: string | null;
  conversion_factor: string | null;
  units: (InspectedElement & {
    factors: { kind: string; exponent: Scalar; scale: number | null; multiplier: Scalar }[];
  })[];
  compartments: Inspected<Compartment>[];
  parameters: Inspected<Parameter>[];
  species: Inspected<Species>[];
  functions: MathElement[];
  assignments: (MathElement & { symbol: string | null })[];
  rules: (MathElement & { kind: Rule["kind"]; variable: string | null })[];
  constraints: (MathElement & { message: string | null })[];
  reactions: (InspectedElement & {
    reversible: boolean | null;
    fast: boolean | null;
    compartment: string | null;
    reactants: Inspected<Reference>[];
    products: Inspected<Reference>[];
    modifiers: Inspected<Modifier>[];
    math?: string | null;
    local_parameters?: Inspected<Omit<Parameter, "constant">>[];
  })[];
  events: (InspectedElement & {
    use_values_from_trigger_time: boolean | null;
    trigger?: string | null;
    initial_value?: boolean | null;
    persistent?: boolean | null;
    delay?: string | null;
    priority?: string | null;
    assignments: (MathElement & { variable: string | null })[];
  })[];
}

export interface Inspection extends InspectedModel, DocumentInfo {
  model_definitions: InspectedModel[];
}

export interface Summary extends DocumentInfo {
  id: string | null;
  name: string | null;
  model_definitions: number;
  units: number;
  compartments: number;
  species: number;
  parameters: number;
  reactions: number;
  rules: number;
  events: number;
  assignments: number;
  functions: number;
  constraints: number;
}
