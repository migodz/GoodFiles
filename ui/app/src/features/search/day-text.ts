// Days as they are typed and shown in a field. The browser's own field speaks the language of
// Windows and has a calendar that looks like no other part of the app.
import { now } from "../../core/params";

/** As in `Between`. */
const dayId = (year: number, month: number, day: number): string =>
  [String(year).padStart(4, "0"), month, day]
    .map((part) => String(part).padStart(2, "0"))
    .join("-");

/** `null` for a day that does not exist, such as February 30. */
function real(year: number, month: number, day: number): string | null {
  const date = new Date(year, month - 1, day);
  const same = date.getMonth() === month - 1 && date.getDate() === day;
  return year >= 1000 && same ? dayId(year, month, day) : null;
}

const MONTHS = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];

/** `Aug 1, 2026` as `8/1/2026`, which is how the app itself writes days in English. */
const withoutNames = (text: string) =>
  text.replace(/^([a-z]{3})[a-z]*\.?\s*(\d+)(?:,?\s+(\d+))?$/i, (all, name, day, year) => {
    const month = MONTHS.indexOf(name.toLowerCase()) + 1;
    return month === 0 ? all : [month, day, year].filter(Boolean).join("/");
  });

/** The nearest of these years that has this day: February 29 is not in each one. */
const firstOf = (years: readonly number[], fits: (year: number) => string | null) =>
  years.map(fits).find((day) => day !== null) ?? null;

const EIGHT_YEARS = [0, 1, 2, 3, 4, 5, 6, 7, 8];

/**
 * The day that was typed, as in the search syntax: `2026/8/1`, `2026年8月1日`, `20260801`,
 * `8/1/2026` or `Aug 1, 2026`. Without a year it is only meant so once typing is `done`: then it
 * is the first one from the `start` on, or without one the last that has been. Empty without a
 * text, `null` when it is no day.
 */
export function dayFrom(typed: string, done: boolean, start = ""): string | null {
  const text = withoutNames(typed.normalize("NFKC").trim());
  if (text === "") return "";
  const parts =
    /^(\d{4})(\d\d)(\d\d)$/.exec(text) ??
    /^(\d+)[-/.年月\s]+(\d+)(?:[-/.月\s]+(\d+))?\s*[日号]?$/.exec(text);
  if (!parts) return null;
  const [, first = "", second = "", third] = parts;
  if (third !== undefined) {
    if (first.length === 4) return real(+first, +second, +third);
    return third.length === 4 ? real(+third, +first, +second) : null;
  }
  if (!done) return null;
  if (start !== "") {
    const years = EIGHT_YEARS.map((more) => Number(start.slice(0, 4)) + more);
    return firstOf(years, (year) => {
      const day = real(year, +first, +second);
      return day !== null && day >= start ? day : null;
    });
  }
  const date = now();
  const today = dayId(date.getFullYear(), date.getMonth() + 1, date.getDate());
  const years = EIGHT_YEARS.map((less) => date.getFullYear() - less);
  return firstOf(years, (year) => {
    const day = real(year, +first, +second);
    return day !== null && day <= today ? day : null;
  });
}

/** As people who speak this language write it, with all its parts. */
export function dayText(day: string, locale: string): string {
  if (day === "") return "";
  const format = new Intl.DateTimeFormat(locale, {
    year: "numeric",
    month: "numeric",
    day: "numeric",
  });
  return format.format(new Date(`${day}T00:00`));
}
