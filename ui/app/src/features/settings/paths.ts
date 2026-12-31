// Paths as they are written in the settings. Windows ignores their letter case.
import { shortName } from "../../core/short-name";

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

/**
 * For a path that is too long: where it begins, and its last two names. The one before the last
 * has at most `room` letters, because the last one tells the folder from others.
 */
export function foldPath(path: string, room = Number.POSITIVE_INFINITY): string {
  const root = rootOf(path);
  const names = namesIn(path);
  const [first = path, ...rest] = root ? [root, ...names] : names;
  const last = rest.pop();
  const around = rest.pop();
  if (last === undefined || around === undefined) return path;
  return [first, ...(rest.length > 0 ? ["…"] : []), shortName(around, room), last].join("\\");
}
