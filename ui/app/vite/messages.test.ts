import { globSync, readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { Translator } from "@goodfiles/i18n";
import { expect, test } from "vitest";
import { parseMessages } from "./messages";

const source = fileURLToPath(new URL("../src/", import.meta.url));

test.each(["zh-CN", "en"] as const)("parsed messages say the same in %s", (locale) => {
  const files = globSync(`{core,features/*}/messages/${locale}.json`, { cwd: source });
  expect(files.length).toBeGreaterThan(3);
  for (const file of files) {
    const texts: Record<string, string> = JSON.parse(readFileSync(source + file, "utf8"));
    // As the build writes it.
    const parsed = JSON.parse(JSON.stringify(parseMessages(texts)));
    const before = new Translator(locale, texts);
    const after = new Translator(locale, parsed);
    for (const [key, text] of Object.entries(texts)) {
      // Without the parser, a text that needs it is an error on the page.
      if (typeof parsed[key] === "string") expect(text).not.toMatch(/[{}'#]/);
      for (const number of [0, 1, 1234.5]) {
        const names = [...text.matchAll(/\{(\w+)/g)].map(([, name]) => name);
        const values = Object.fromEntries(names.map((name) => [name, number]));
        expect(after.t(key, values), key).toBe(before.t(key, values));
      }
    }
  }
});
