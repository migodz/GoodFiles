// Messages are ICU MessageFormat, one file per feature and language. Simplified Chinese is
// the reference; adding a language means adding files and one entry in `locales`.
import { IntlMessageFormat } from "intl-messageformat";

export const locales = ["zh-CN", "en"] as const;
export type Locale = (typeof locales)[number];
export type Catalog = Readonly<Record<string, string>>;
export type MessageValues = Record<string, string | number | Date>;

export function resolveLocale(preferred: readonly string[]): Locale {
  for (const tag of preferred) {
    const language = tag.toLowerCase().split("-")[0];
    if (language === "zh") return "zh-CN";
    if (language === "en") return "en";
  }
  return "en";
}

const UNITS = ["B", "KB", "MB", "GB", "TB", "PB"];

export class Translator {
  readonly locale: Locale;
  #catalog: Catalog;
  #formats = new Map<string, IntlMessageFormat>();
  #collator: Intl.Collator;

  constructor(locale: Locale, catalog: Catalog) {
    this.locale = locale;
    this.#catalog = catalog;
    this.#collator = new Intl.Collator(locale, { numeric: true });
  }

  /** Text for a key. An unknown key is shown as it is, so it stands out in screenshots. */
  t = (key: string, values?: MessageValues): string => {
    const message = this.#catalog[key];
    if (message === undefined) return key;
    let format = this.#formats.get(key);
    if (!format) {
      format = new IntlMessageFormat(message, this.locale, undefined, { ignoreTag: true });
      this.#formats.set(key, format);
    }
    return String(format.format(values));
  };

  has(key: string): boolean {
    return key in this.#catalog;
  }

  number(value: number): string {
    return new Intl.NumberFormat(this.locale).format(value);
  }

  /** File size with binary steps, as Windows counts: 1 KB is 1,024 bytes. */
  bytes(value: number): string {
    let step = 0;
    let amount = value;
    while (amount >= 1000 && step < UNITS.length - 1) {
      amount /= 1024;
      step += 1;
    }
    const digits = step > 0 && amount < 100 ? 1 : 0;
    const number = new Intl.NumberFormat(this.locale, { maximumFractionDigits: digits });
    return `${number.format(amount)} ${UNITS[step]}`;
  }

  compare = (a: string, b: string): number => this.#collator.compare(a, b);
}
