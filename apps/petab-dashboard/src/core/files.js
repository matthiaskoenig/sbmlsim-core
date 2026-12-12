// An upload as the files of a PEtab problem: files, a folder or a zip become the texts of the
// problem by the names its YAML gives them, the names relative to the folder of the YAML.
//
// What the files say is the engine's to check: a file the YAML names and the upload lacks, and
// a problem of PEtab v1, are refused by `openPetab` with the name of the file or the version.

import { unzipSync } from "fflate";

/** The files of a PEtab problem: its YAML, its tables and its models. */
export const PETAB_FILE = /\.(ya?ml|tsv|xml|sbml)$/i;

/** The README of a problem, which the page shows beside it and the engine never reads. */
const README = /(^|\/)readme\.md$/i;

/** An upload which holds no problem, with what it lacks. */
export class UploadError extends Error {
  constructor(message) {
    super(message);
    this.name = "UploadError";
  }
}

/** Whether a path is a file of the system, which no problem names (`.DS_Store`, `__MACOSX/`). */
function hidden(path) {
  return path.split("/").some((part) => part.startsWith(".") || part === "__MACOSX");
}

/** The text of a file: a string as it is, bytes as UTF-8. */
function textOf(path, data) {
  if (typeof data === "string") return data;
  try {
    return new TextDecoder("utf-8", { fatal: true }).decode(data);
  } catch {
    throw new UploadError(`${path} is no text in UTF-8`);
  }
}

/** The folder of a path, with its slash, `""` for a file at the top. */
function folder(path) {
  const k = path.lastIndexOf("/");
  return k < 0 ? "" : path.slice(0, k + 1);
}

/**
 * The files of a problem from the entries of an upload.
 *
 * @param {{path: string, data: string|Uint8Array}[]} entries the files with their paths
 * @returns {{files: Record<string, string>, yaml: string, readme: string|null}} the texts of the
 *   files of PEtab by their names relative to the YAML, the name of the YAML and the text of the
 *   README beside it
 * @throws {UploadError} for an upload without a file of PEtab, without a YAML, or with
 *   several YAML files of which none is `problem.yaml`
 */
export function problemFiles(entries) {
  const all = entries
    .map(({ path, data }) => ({ path: path.replace(/\\/g, "/").replace(/^\/+/, ""), data }))
    .filter(({ path }) => !hidden(path));
  const kept = all.filter(({ path }) => PETAB_FILE.test(path));
  if (kept.length === 0) {
    throw new UploadError("The upload has no file of a PEtab problem: its YAML, its TSV tables and its SBML model.");
  }
  const yamls = kept.filter(({ path }) => /\.ya?ml$/i.test(path)).map(({ path }) => path);
  if (yamls.length === 0) {
    throw new UploadError("The upload has no YAML file: a PEtab problem is opened by its problem.yaml.");
  }
  let yaml = yamls[0];
  if (yamls.length > 1) {
    const named = yamls
      .filter((path) => /(^|\/)problem\.ya?ml$/i.test(path))
      .sort((a, b) => a.split("/").length - b.split("/").length);
    if (named.length === 0) {
      throw new UploadError(
        `The upload has ${yamls.length} YAML files and none is problem.yaml: ${yamls.sort().join(", ")}.`,
      );
    }
    yaml = named[0];
  }
  const base = folder(yaml);
  const files = {};
  for (const { path, data } of kept) {
    if (!path.startsWith(base)) continue;
    files[path.slice(base.length)] = textOf(path, data);
  }
  const readme = all.find(({ path }) => README.test(path) && folder(path) === base);
  return { files, yaml: yaml.slice(base.length), readme: readme ? textOf(readme.path, readme.data) : null };
}

/**
 * The entries of a zip: its files with their paths, without its folders.
 *
 * @param {Uint8Array} bytes the zip
 * @returns {{path: string, data: Uint8Array}[]} the files
 * @throws {UploadError} for bytes which are no zip
 */
export function unzip(bytes) {
  let content;
  try {
    content = unzipSync(bytes, { filter: (file) => !file.name.endsWith("/") && !hidden(file.name) });
  } catch (error) {
    throw new UploadError(`The zip could not be read: ${error.message}`);
  }
  return Object.entries(content).map(([path, data]) => ({ path, data }));
}

/**
 * The entries of the files a reader chose or dropped: a zip is unpacked, a file of a folder
 * keeps its path in the folder.
 *
 * @param {Iterable<File|{file: File, path: string}>} chosen the files, a dropped one with its
 *   path in the dropped folder
 * @returns {Promise<{path: string, data: string|Uint8Array}[]>} the entries
 */
export async function readUpload(chosen) {
  const entries = [];
  for (const item of chosen) {
    const file = item.file ?? item;
    const path = item.path || file.webkitRelativePath || file.name;
    if (/\.zip$/i.test(file.name)) {
      entries.push(...unzip(new Uint8Array(await file.arrayBuffer())));
    } else if (PETAB_FILE.test(file.name) || README.test(file.name)) {
      entries.push({ path, data: await file.text() });
    }
  }
  return entries;
}
