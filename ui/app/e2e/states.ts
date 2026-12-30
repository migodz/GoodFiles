// Collects `states.ts` of every feature: the states that are photographed for review.
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
import type { ScreenState } from "../src/core/feature";

const source = join(import.meta.dirname, "../src/features");
const ids = readdirSync(source);

const files = ids.map((id) => join(source, id, "states.ts")).filter((file) => existsSync(file));
export const states: readonly ScreenState[] = (
  await Promise.all(files.map((file) => import(pathToFileURL(file).href)))
).flatMap((module: { default: readonly ScreenState[] }) => module.default);

/** The longest part of a message, of a feature or a common one, that does not depend on values. */
export function messagePart(key: string, lang: string): string {
  const own = join(source, key.split(".")[0] ?? "", "messages");
  const folder = existsSync(own) ? own : join(source, "../core/messages");
  const messages: Record<string, string> = JSON.parse(
    readFileSync(join(folder, `${lang}.json`), "utf8"),
  );
  let depth = 0;
  let parts = "";
  for (const char of messages[key] ?? "") {
    if (char === "{") depth++;
    parts += depth === 0 ? char : "\n";
    if (char === "}") depth--;
  }
  const longest = parts
    .split("\n")
    .map((part) => part.trim())
    .toSorted((a, b) => b.length - a.length)[0];
  if (!longest) throw new Error(`${key} has no fixed text; look for a role instead`);
  return longest;
}
