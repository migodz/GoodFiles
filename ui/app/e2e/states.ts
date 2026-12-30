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

/** Text of a feature's message up to its first value. */
export function messageStart(key: string, lang: string): string {
  const file = join(source, key.split(".")[0] ?? "", "messages", `${lang}.json`);
  const messages: Record<string, string> = JSON.parse(readFileSync(file, "utf8"));
  const text = messages[key]?.split("{")[0];
  if (!text) throw new Error(`No text to look for in ${key}`);
  return text;
}
