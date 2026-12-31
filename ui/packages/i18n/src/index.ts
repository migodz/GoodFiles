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

const LATIN_EDGE = /^[A-Za-z\d]|[A-Za-z\d]$/;
/** Stands where a value begins or ends. No text has it: it is from the private use area. */
const EDGE = "\uE000";
const MISSING_SPACE =
  /(?<=\p{Script=Han})\uE000(?=[A-Za-z\d])|(?<=[A-Za-z\d])\uE000(?=\p{Script=Han})/gu;

/**
 * Puts the space between Chinese and Latin text where a message cannot know that it is needed:
 * `{time}使用` becomes `昨天 16:20 使用` as well as `5 分钟前使用`.
 */
function spaced(format: IntlMessageFormat, values: MessageValues): string {
  const marked = Object.entries(values).map(([name, value]) => [
    name,
    typeof value === "string" && LATIN_EDGE.test(value) ? EDGE + value + EDGE : value,
  ]);
  const text = String(format.format(Object.fromEntries(marked)));
  return text.replace(MISSING_SPACE, " ").replaceAll(EDGE, "");
}

/** Formats are kept, because lists call them for every row. Methods can be taken apart. */
export class Translator {
  readonly locale: Locale;
  #catalog: Catalog;
  #formats = new Map<string, IntlMessageFormat>();
  #collator: Intl.Collator;
  #number: Intl.NumberFormat;
  #decimal: Intl.NumberFormat;
  #integer: Intl.NumberFormat;
  #percent: Intl.NumberFormat;
  #time: Intl.DateTimeFormat;
  #day: Intl.DateTimeFormat;
  #dayWithYear: Intl.DateTimeFormat;

  constructor(locale: Locale, catalog: Catalog) {
    this.locale = locale;
    this.#catalog = catalog;
    this.#collator = new Intl.Collator(locale, { numeric: true });
    this.#number = new Intl.NumberFormat(locale);
    this.#decimal = new Intl.NumberFormat(locale, { maximumFractionDigits: 1 });
    this.#integer = new Intl.NumberFormat(locale, { maximumFractionDigits: 0 });
    this.#percent = new Intl.NumberFormat(locale, { style: "percent", maximumFractionDigits: 0 });
    this.#time = new Intl.DateTimeFormat(locale, {
      hour: locale === "en" ? "numeric" : "2-digit",
      minute: "2-digit",
      hourCycle: locale === "en" ? "h12" : "h23",
    });
    const day = { month: locale === "en" ? "short" : "long", day: "numeric" } as const;
    this.#day = new Intl.DateTimeFormat(locale, day);
    this.#dayWithYear = new Intl.DateTimeFormat(locale, { ...day, year: "numeric" });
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
    if (values && this.locale === "zh-CN") return spaced(format, values);
    return String(format.format(values));
  };

  has = (key: string): boolean => key in this.#catalog;

  number = (value: number): string => this.#number.format(value);

  /** `42%` from 0.429: it is not done before it is done. */
  percent = (value: number): string => this.#percent.format(Math.floor(value * 100) / 100);

  /** File size with binary steps, as Windows counts: 1 KB is 1,024 bytes. */
  bytes = (value: number): string => {
    let step = 0;
    let amount = value;
    while (amount >= 1000 && step < UNITS.length - 1) {
      amount /= 1024;
      step += 1;
    }
    const number = step > 0 && amount < 100 ? this.#decimal : this.#integer;
    return `${number.format(amount)} ${UNITS[step]}`;
  };

  /** `18:30` or `6:30 PM`. */
  time = (date: Date): string => this.#time.format(date).replace(/\s/, " ");

  /** `12 月 28 日` or `Dec 28`; with the year when asked. */
  day = (date: Date, withYear = false): string => {
    const text = (withYear ? this.#dayWithYear : this.#day).format(date);
    if (this.locale !== "zh-CN") return text;
    return text.replace(/\d(?=[年月日])|[年月](?=\d)/g, "$& ");
  };

  compare = (a: string, b: string): number => this.#collator.compare(a, b);
}
