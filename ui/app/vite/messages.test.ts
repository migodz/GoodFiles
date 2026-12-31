import { globSync, readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { type Catalog, Translator } from "@goodfiles/i18n";
import { expect, test } from "vitest";
import { messages, parseMessages } from "./messages";

const source = fileURLToPath(new URL("../src/", import.meta.url));

test.each(["zh-CN", "en"] as const)("parsed messages say the same in %s", (locale) => {
  const files = globSync(`{core,features/*}/messages/${locale}.json`, { cwd: source });
  expect(files.length).toBeGreaterThan(3);
  for (const file of files) {
    const texts: Record<string, string> = JSON.parse(readFileSync(source + file, "utf8"));
    // As the build writes it.
    const parsed = JSON.parse(JSON.stringify(parseMessages(texts, locale)));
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

test("the locale decides how the time is written", () => {
  const texts = { at: "{at, time, ::jmm}" };
  const at = new Date(2026, 0, 2, 22, 5);
  for (const locale of ["zh-CN", "en"] as const) {
    const text = new Translator(locale, texts).t("at", { at });
    expect(new Translator(locale, parseMessages(texts, locale) as Catalog).t("at", { at })).toBe(
      text,
    );
  }
});

test("a message with a mistake is named", () => {
  expect(() => parseMessages({ "a.good": "{x}", "a.bad": "{x" }, "en")).toThrow("a.bad");
});

test("the build fails when the parser is part of the interface", () => {
  const { generateBundle } = messages();
  if (typeof generateBundle !== "function") throw new Error("not a function");
  const build = (...files: string[]) => {
    const context = {
      getModuleIds: () => files.map((file) => `/x/node_modules/${file}`),
      error: (text: string) => {
        throw new Error(text);
      },
    };
    Reflect.apply(generateBundle, context, [{}, {}, true]);
  };
  const parser = "@formatjs/icu-messageformat-parser";
  build("react/index.js", `${parser}/no-parser.js`);
  expect(() => build(`${parser}/no-parser.js`, `${parser}/index.js`)).toThrow("again");
});
