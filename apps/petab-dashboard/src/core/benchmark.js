// The problems of the PEtab benchmark collection, as `benchmark/index.json` lists them (written by
// `uv run scripts/petab_benchmark.py index` from the pinned commit of the collection): a problem
// the collection has in PEtab v2 is downloaded from GitHub at that commit, one it has in PEtab v1
// only from the conversion to PEtab v2 of sbmlsim which the build serves beside the page
// (`public/benchmark/`, written by `npm run assets`). Nothing is loaded before a problem is opened.

import index from "../../benchmark/index.json";

/** The collection: its repository, commit and license, and its problems. */
export const COLLECTION = { repository: index.repository, commit: index.commit, license: index.license };

/** The problems of the collection, in the order of their ids. */
export const BENCHMARK = index.problems;

/** The outcome of a problem in the tests of sbmlsim-core, as a page says it. */
const STATUS = {
  pass: { label: "Verified", tone: "ok", text: "Its simulations and log-likelihood agree with the collection and AMICI in the tests of sbmlsim-core." },
  tolerance: { label: "Differs", tone: "warn", text: "It runs, but a simulation or the log-likelihood differs from the reference in the tests of sbmlsim-core." },
  conversion: { label: "Unsupported", tone: "danger", text: "It could not be converted to PEtab v2." },
  error: { label: "Unsupported", tone: "danger", text: "The engine cannot read, compile or simulate it." },
  excluded: { label: "Not tested", tone: "", text: "The tests of sbmlsim-core leave it out." },
};

/**
 * The outcome of a problem: its `label`, its `tone` (a class of a badge), the `text` of a page and
 * the `reason` of the tests, and whether the dashboard can open it.
 *
 * @param {object} entry a problem of `BENCHMARK`
 */
export function statusOf(entry) {
  const status = STATUS[entry.status] ?? STATUS.error;
  return { ...status, reason: entry.reason ?? null, openable: Boolean(entry.encoding) && entry.files?.length > 0 };
}

/**
 * The author, the journal and the year of a problem, out of its id (`Boehm_JProteomeRes2014`).
 *
 * @param {string} id the id of the problem
 * @returns {{author: string, journal: string, year: string}}
 */
export function citationOf(id) {
  const [author, rest = ""] = id.split("_");
  const parts = rest.match(/^(.*?)(\d{4})$/);
  // the words of the journal: `JProteomeRes` is `J Proteome Res`, `MBoC` and `PNAS` stay
  const journal = (parts ? parts[1] : rest).replace(/([A-Z])(?=[A-Z][a-z]{2,})/g, "$1 ").replace(/([a-z]{2,})(?=[A-Z])/g, "$1 ");
  return { author, journal, year: parts ? parts[2] : "" };
}

/**
 * A reference of an SBML model as a link: a DOI, a PubMed id or a model of BioModels.
 *
 * @param {string} uri the URI of the reference (`http://identifiers.org/doi/10.1021/pr5006923`)
 * @returns {{label: string, href: string}}
 */
export function referenceLink(uri) {
  const doi = uri.match(/(?:identifiers\.org\/doi\/|doi\.org\/)(.+)$/i);
  if (doi) return { label: `doi:${doi[1]}`, href: `https://doi.org/${doi[1]}` };
  const pubmed = uri.match(/identifiers\.org\/pubmed\/(\d+)$/i);
  if (pubmed) return { label: `PubMed ${pubmed[1]}`, href: `https://pubmed.ncbi.nlm.nih.gov/${pubmed[1]}/` };
  const biomodels = uri.match(/identifiers\.org\/biomodels\.db\/(\w+)$/i);
  if (biomodels) return { label: `BioModels ${biomodels[1]}`, href: `https://www.ebi.ac.uk/biomodels/${biomodels[1]}` };
  return { label: uri.replace(/^https?:\/\//, ""), href: uri };
}

/** The folder of a problem on GitHub at the commit: the encoding it is read from, or PEtab v1. */
export function sourceUrl(entry) {
  const folder = entry.encoding === "collection" ? "v2" : "v1";
  return `https://github.com/${COLLECTION.repository}/tree/${COLLECTION.commit}/problems/${entry.id}/${folder}`;
}

/**
 * Where the files of a problem are: the raw files on GitHub at the commit for an encoding of the
 * collection, the folder beside the page for a conversion.
 *
 * @param {object} entry a problem of `BENCHMARK`
 * @param {string} base the URL the page is served from (`import.meta.env.BASE_URL`)
 */
export function filesUrl(entry, base = "./") {
  if (entry.encoding === "collection") {
    return `https://raw.githubusercontent.com/${COLLECTION.repository}/${COLLECTION.commit}/problems/${entry.id}/v2/`;
  }
  return `${base.endsWith("/") ? base : `${base}/`}benchmark/${entry.id}/`;
}

/** The size of a download as a reader reads it. */
export function formatBytes(bytes) {
  if (bytes < 1000) return `${bytes} B`;
  if (bytes < 1e6) return `${Math.round(bytes / 1000)} kB`;
  return `${(bytes / 1e6).toFixed(1)} MB`;
}

/**
 * The files of a problem by their names, downloaded.
 *
 * @param {object} entry a problem of `BENCHMARK`
 * @param {object} [options]
 * @param {typeof fetch} [options.fetch] the fetch of the page, or a test's
 * @param {string} [options.base] the URL the page is served from
 * @param {(done: number, total: number) => void} [options.onProgress] the files downloaded so far
 * @returns {Promise<Record<string, string>>}
 */
export async function benchmarkFiles(entry, { fetch: get = globalThis.fetch, base = "./", onProgress } = {}) {
  if (!statusOf(entry).openable) throw new Error(`${entry.id} has no encoding in PEtab v2 the dashboard can read`);
  const url = filesUrl(entry, base);
  const where = entry.encoding === "collection" ? "GitHub" : "this site";
  let done = 0;
  onProgress?.(0, entry.files.length);
  const texts = await Promise.all(
    entry.files.map(async ({ name }) => {
      let response;
      try {
        response = await get(`${url}${name}`);
      } catch (error) {
        throw new Error(`the file ${name} of ${entry.id} could not be downloaded from ${where} (${error.message}): is the network on?`);
      }
      if (!response.ok) {
        const missing = response.status === 404 && entry.encoding === "converted"
          ? ": this build of the dashboard carries no conversions of the collection (npm run assets after uv run scripts/petab_benchmark.py download)"
          : "";
        throw new Error(`the file ${name} of ${entry.id} could not be downloaded from ${where}: HTTP ${response.status}${missing}`);
      }
      const text = await response.text();
      done += 1;
      onProgress?.(done, entry.files.length);
      return text;
    }),
  );
  return Object.fromEntries(entry.files.map(({ name }, k) => [name, texts[k]]));
}
