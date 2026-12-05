// Looks for text in what a desk keeps and says: in files, as UTF-8 and as UTF-16, and in texts.
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';

/** How many files a scan reads at most. */
const FILES = 50_000;

/**
 * Every file under `folders` that are there.
 * @param {string[]} folders
 */
function filesIn(folders) {
  /** @type {string[]} */
  const found = [];
  for (const folder of folders.filter((there) => existsSync(there))) {
    for (const entry of readdirSync(folder, { recursive: true, withFileTypes: true })) {
      if (entry.isFile()) found.push(join(entry.parentPath, entry.name));
    }
  }
  if (found.length > FILES) throw new Error(`${String(found.length)} files are too many to scan`);
  return found;
}

/**
 * Reads the files under `folders`, and the `texts` with their names, so that `where` says where
 * a needle is. Throws if it cannot read a file.
 * @param {string[]} folders
 * @param {Record<string, string>} texts
 */
export function scan(folders, texts) {
  /** @type {[string, Buffer][]} */
  const read = filesIn(folders).map((file) => [file, readFileSync(file)]);
  for (const [name, text] of Object.entries(texts)) read.push([name, Buffer.from(text)]);
  return {
    count: read.length,
    /**
     * Where `needle` is, as UTF-8 or as UTF-16.
     * @param {string} needle
     */
    where(needle) {
      const forms = [Buffer.from(needle), Buffer.from(needle, 'utf16le')];
      return read
        .filter(([, bytes]) => forms.some((form) => bytes.includes(form)))
        .map(([at]) => at);
    },
  };
}
