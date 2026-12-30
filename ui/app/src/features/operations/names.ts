// What a name may be on Windows. The host has the last word; this tells the reason at once.

/** Longest name of a file, in UTF-16 units. */
export const LONGEST_NAME = 255;

/** Characters that no name may contain, as they are shown to people. */
export const FORBIDDEN = '\\ / : * ? " < > |';

export type NameProblem = "empty" | "characters" | "reserved" | "trailing" | "tooLong";

// biome-ignore lint/suspicious/noControlCharactersInRegex: they are not allowed either
const forbidden = /[\\/:*?"<>|\u0000-\u001f]/;
const reserved = /^(con|prn|aux|nul|conin\$|conout\$|com[1-9¹²³]|lpt[1-9¹²³]) *(\.|$)/i;

export function nameProblem(name: string): NameProblem | null {
  if (name.trim() === "") return "empty";
  if (forbidden.test(name)) return "characters";
  if (reserved.test(name)) return "reserved";
  if (/[. ]$/.test(name)) return "trailing";
  return name.length > LONGEST_NAME ? "tooLong" : null;
}

/** Where the extension begins, with its dot. A folder has none, nor has `.gitignore`. */
export function extensionStart(name: string, isFolder: boolean): number {
  const dot = name.lastIndexOf(".");
  return isFolder || dot <= 0 ? name.length : dot;
}
