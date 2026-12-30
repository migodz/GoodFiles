import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { locales } from "@goodfiles/i18n";
import { IntlMessageFormat } from "intl-messageformat";
import { expect, test } from "vitest";

const source = join(import.meta.dirname, "..");
const folders = [
  { id: "core", path: join(source, "core/messages") },
  ...readdirSync(join(source, "features")).map((id) => ({
    id,
    path: join(source, "features", id, "messages"),
  })),
];

const read = (folder: string, locale: string): Record<string, string> =>
  JSON.parse(readFileSync(join(folder, `${locale}.json`), "utf8"));

/** Names of the values a message needs, found by walking its parsed parts. */
function valuesOf(message: string, locale: string): string[] {
  const names = new Set<string>();
  const walk = (node: unknown): void => {
    if (Array.isArray(node)) node.forEach(walk);
    else if (typeof node === "object" && node !== null) {
      const { type, value } = node as { type?: number; value?: unknown };
      // Types 1 to 6 are values, dates, numbers and choices; 0 is plain text.
      if (typeof type === "number" && type > 0 && type < 7) names.add(String(value));
      for (const child of Object.values(node)) walk(child);
    }
  };
  walk(new IntlMessageFormat(message, locale, undefined, { ignoreTag: true }).getAst());
  return [...names].sort();
}

test.each(folders)("$id has the same messages in every language", ({ id, path }) => {
  const [reference = "zh-CN", ...others] = locales;
  const expected = read(path, reference);
  for (const key of Object.keys(expected)) {
    if (id !== "core") expect(key, "keys start with the feature").toMatch(new RegExp(`^${id}\\.`));
  }
  expect(Object.keys(expected)).toEqual(Object.keys(expected).toSorted());
  for (const locale of others) {
    const messages = read(path, locale);
    expect(Object.keys(messages)).toEqual(Object.keys(expected));
    for (const [key, text] of Object.entries(messages)) {
      expect(text.trim(), `${key} in ${locale}`).not.toBe("");
      expect(valuesOf(text, locale), `values of ${key}`).toEqual(
        valuesOf(expected[key] ?? "", reference),
      );
    }
  }
});

test("Chinese text uses full-width punctuation and no doubled spaces", () => {
  for (const { path } of folders) {
    for (const [key, text] of Object.entries(read(path, "zh-CN"))) {
      const plain = text.replace(/\{[^{}]*\}/g, "X");
      expect(plain, key).not.toMatch(/[\u4e00-\u9fff][,;:!?]|[\u4e00-\u9fff]\.(?!\w)| {2}/);
    }
  }
});
