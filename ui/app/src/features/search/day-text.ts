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

/**
 * The day that was typed, as in the search syntax: `2026/8/1`, `2026年8月1日`, `20260801` or
 * `8/1/2026`. Without a year it is the last one that has been, and only meant so once typing is
 * `done`. Empty without a text, `null` when it is no day.
 */
export function dayFrom(typed: string, done: boolean): string | null {
  const text = typed.normalize("NFKC").trim();
  if (text === "") return "";
  const parts =
    /^(\d{4})(\d\d)(\d\d)$/.exec(text) ??
    /^(\d+)[-/.年月\s]+(\d+)(?:[-/.月\s]+(\d+))?\s*日?$/.exec(text);
  if (!parts) return null;
  const [, first = "", second = "", third] = parts;
  if (third !== undefined) {
    if (first.length === 4) return real(+first, +second, +third);
    return third.length === 4 ? real(+third, +first, +second) : null;
  }
  if (!done) return null;
  const today = now();
  const year = today.getFullYear();
  const last = real(year, +first, +second);
  const isPast = last !== null && last <= dayId(year, today.getMonth() + 1, today.getDate());
  return isPast ? last : real(year - 1, +first, +second);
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
