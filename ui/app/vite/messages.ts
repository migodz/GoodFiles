// Parses the messages when the interface is built, so that the parser is not part of the start
// and no message has to be parsed while a page is drawn.
import { IntlMessageFormat } from "intl-messageformat";
import type { Plugin } from "vite";

const PARSER = "@formatjs/icu-messageformat-parser";

/** Plain texts stay as they are, see `SYNTAX` in ui/packages/i18n/src/index.ts. */
export function parseMessages(messages: Readonly<Record<string, string>>): Record<string, unknown> {
  const parsed = Object.entries(messages).map(([key, text]) => {
    if (!/[{}'#]/.test(text)) return [key, text];
    return [key, new IntlMessageFormat(text, "en", undefined, { ignoreTag: true }).getAst()];
  });
  return Object.fromEntries(parsed);
}

export function messages(): Plugin {
  return {
    name: "goodfiles:messages",
    enforce: "pre",
    apply: "build",
    resolveId(name, importer) {
      return name === PARSER ? this.resolve(`${PARSER}/no-parser.js`, importer) : null;
    },
    transform(code, id) {
      if (!/\/messages\/[\w-]+\.json$/.test(id)) return null;
      return { code: JSON.stringify(parseMessages(JSON.parse(code))), map: null };
    },
  };
}
