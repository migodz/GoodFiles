import { breadcrumbsOf } from "../folder/path";

/** Windows ignores the letter case of paths. */
export const pathKey = (path: string): string => path.replace(/\\+$/, "").toLowerCase();

/** Whether a path is one of these. */
export const isAmong = (path: string, paths: readonly string[]): boolean =>
  paths.some((each) => pathKey(each) === pathKey(path));

/** Whether a path is one of these folders or lies somewhere below one. */
export function isInside(path: string, folders: readonly string[]): boolean {
  const own = `${pathKey(path)}\\`;
  return folders.some((folder) => own.startsWith(`${pathKey(folder)}\\`));
}

/** The drive or share. Requests are divided by it: a slow one does not hold up the others. */
export const rootOf = (path: string): string => breadcrumbsOf(path)[0]?.path ?? path;

/** The name and its extension with the dot, which folders do not have. */
export function nameParts(path: string, folder: boolean): { name: string; extension: string } {
  const name = path.split("\\").filter(Boolean).at(-1) ?? path;
  return { name, extension: (!folder && /(?<=.)\.[^. ]+$/.exec(name)?.[0]) || "" };
}

/** Folders above, the nearest last. Without the drive, unless there is nothing else. */
export function foldersAbove(path: string): readonly string[] {
  const labels = breadcrumbsOf(path)
    .slice(0, -1)
    .map(({ label }) => label);
  return labels.length > 1 ? labels.slice(1) : labels;
}
