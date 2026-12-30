// Names that the interface chooses by itself.
import { extensionStart } from "./names";

/** `name`, or the first of `name (2)`, `name (3)`… that is free. */
export function freeName(
  name: string,
  isFolder: boolean,
  taken: (name: string) => boolean,
): string {
  const stem = extensionStart(name, isFolder);
  let free = name;
  for (let i = 2; taken(free); i++) free = `${name.slice(0, stem)} (${i})${name.slice(stem)}`;
  return free;
}

interface Named {
  name: string;
  isFolder: boolean;
}

/** Without its extension: like the only item, or like the folder that several are in. */
export function archiveName(items: readonly Named[], folder: string): string {
  const [first] = items;
  if (!first) return "";
  const own = first.name.slice(0, extensionStart(first.name, first.isFolder));
  // The root of a drive has a letter and a colon, which no file can be called.
  const parent = /[\\/]([^\\/:]+)[\\/]*$/.exec(folder)?.[1];
  return items.length > 1 && parent ? parent : own;
}

/** Whether more than one item would lie loose in the folder that an archive is unpacked to. */
export function hasSeveralAtTop(paths: readonly string[]): boolean {
  const tops = new Set(paths.map((path) => path.split("/")[0]).filter(Boolean));
  return tops.size !== 1;
}

/** The folder that an archive is unpacked to: `photos.tar.gz` becomes `photos`. */
export const unpackedName = (archive: string): string =>
  archive.replace(/(?<=.)(\.tar)?\.[^.]+$/i, "") || archive;
