// Parses the messages when the interface is built, so that the parser is not part of the start
// and no message has to be parsed while a page is drawn.
import { isPlain } from "@goodfiles/i18n";
import { IntlMessageFormat } from "intl-messageformat";
import type { Plugin } from "vite";

const PARSER = "@formatjs/icu-messageformat-parser";

/** Plain texts stay as they are. The locale decides, for example, between 12 and 24 hours. */
export function parseMessages(
  messages: Readonly<Record<string, string>>,
  locale: string,
): Record<string, unknown> {
  const parse = (key: string, text: string) => {
    if (isPlain(text)) return text;
    try {
      return new IntlMessageFormat(text, locale, undefined, { ignoreTag: true }).getAst();
    } catch (cause) {
      throw new Error(`The message ${key} cannot be parsed: ${cause}`, { cause });
    }
  };
  return Object.fromEntries(Object.entries(messages).map(([key, text]) => [key, parse(key, text)]));
}

/** `en` for `…/messages/en.json`. */
export const localeOf = (id: string | null): string | undefined =>
  /\/messages\/([\w-]+)\.json$/.exec(id ?? "")?.[1];

const isParser = (id: string) => id.includes(`/${PARSER}/`) && !/\/(no-parser|types)\.js$/.test(id);

export function messages(): Plugin {
  return {
    name: "goodfiles:messages",
    enforce: "pre",
    apply: "build",
    resolveId(name, importer) {
      return name === PARSER ? this.resolve(`${PARSER}/no-parser.js`, importer) : null;
    },
    transform(code, id) {
      const locale = localeOf(id);
      if (!locale) return null;
      return { code: JSON.stringify(parseMessages(JSON.parse(code), locale)), map: null };
    },
    generateBundle() {
      // For example when a new version of the package is imported under another name.
      const parser = [...this.getModuleIds()].find(isParser);
      if (parser) this.error(`The parser for messages is part of the interface again: ${parser}`);
    },
  };
}
