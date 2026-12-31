// Paths as they are written in the settings. Windows ignores their letter case.

/** The end marks where a name stops, so that `D:\Work` does not contain `D:\Works`. */
const comparable = (path: string) => `${path.replace(/\\+$/, "")}\\`.toLowerCase();

export const isSame = (a: string, b: string): boolean => comparable(a) === comparable(b);

/** Also for the folder itself. */
export const isWithin = (path: string, folder: string): boolean =>
  comparable(path).startsWith(comparable(folder));

const ROOT = /^(?:[A-Za-z]:|\\\\[^\\]+\\[^\\]+)(?=\\|$)/;

const rootOf = (path: string): string => ROOT.exec(path)?.[0] ?? "";
const namesIn = (path: string): string[] =>
  path.slice(rootOf(path).length).split("\\").filter(Boolean);

/** A whole drive or a shared folder. */
export const isRoot = (path: string): boolean => namesIn(path).length === 0;

/** The last name of a folder; a drive or a share as it is written. */
export const nameOf = (path: string): string => namesIn(path).at(-1) ?? path;

/** For a path that is too long: where it begins, and its last two names, or another number. */
export function foldPath(path: string, kept = 2): string {
  const root = rootOf(path);
  const names = namesIn(path);
  const [first, ...rest] = root ? [root, ...names] : names;
  return rest.length > kept ? [first, "…", ...rest.slice(-kept)].join("\\") : path;
}

/** The folder that something is in, `null` for a whole drive or a shared folder. */
export function parentOf(path: string): string | null {
  const names = namesIn(path);
  if (names.length === 0) return null;
  const root = rootOf(path);
  return names.length > 1 ? [root, ...names.slice(0, -1)].join("\\") : `${root}\\`;
}
