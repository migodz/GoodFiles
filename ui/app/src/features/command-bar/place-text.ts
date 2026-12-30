// Where files are and when they changed, in the few words that a result has room for.
import type { Location } from "@goodfiles/contracts";
import type { Translator } from "@goodfiles/i18n";
import { locationOf } from "../../core/locations";
import { now } from "../../core/params";

/** The folder that something is in, `null` for a drive or a share. */
export function parentFolder(path: string): string | null {
  const parts = /^(\\\\[^\\]+\\[^\\]+|[A-Za-z]:)\\(?:(.*)\\)?[^\\]+\\?$/.exec(path);
  if (!parts) return null;
  const [, root = "", rest] = parts;
  return rest ? `${root}\\${rest}` : `${root}\\`;
}

/** So many folders are written in full. */
const FULL = 3;

/**
 * The folder as `Work / … / Archive / 2025`. The drive says little about files that are in
 * folders of their own; other places can be away, so their name is shown.
 */
export function placeText(folder: string, locations: readonly Location[]): string {
  const location = locationOf(folder, locations);
  const root = location?.path ?? /^(\\\\[^\\]+\\[^\\]+|[A-Za-z]:)/.exec(folder)?.[0] ?? "";
  const label = location?.label ?? root;
  const parts = folder.slice(root.length).split("\\").filter(Boolean);
  if (parts.length === 0) return label;
  if (location && location.kind !== "fixed") parts.unshift(label);
  const short = parts.length > FULL ? [parts[0], "…", ...parts.slice(-2)] : parts;
  return short.join(" / ");
}

/** So many letters of it, and a sign that there are more. */
export function beginningOf(text: string, most: number): string {
  const letters = [...text];
  return letters.length > most ? `${letters.slice(0, most).join("")}…` : text;
}

/**
 * A name that is too long for its place, without its middle: the end tells versions apart and
 * shows the type. `room` counts letters; Chinese characters take twice as much.
 */
export function shortName(name: string, room: number): string {
  const letters = [...name];
  const widthOf = (letter: string) => ((letter.codePointAt(0) ?? 0) > 0x2e7f ? 2 : 1);
  if (letters.reduce((sum, letter) => sum + widthOf(letter), 0) <= room) return name;
  const take = (from: string[], most: number) => {
    let width = 0;
    const end = from.findIndex((letter) => {
      width += widthOf(letter);
      return width > most;
    });
    return end < 0 ? from : from.slice(0, end);
  };
  const tail = take(letters.toReversed(), room / 3).toReversed();
  return `${take(letters, (room * 2) / 3 - 1).join("")}…${tail.join("")}`;
}

const dayNumber = (d: Date) => Date.UTC(d.getFullYear(), d.getMonth(), d.getDate()) / 86_400_000;

let months: { locale: string; format: Intl.DateTimeFormat } | null = null;

/** `2025 年 9 月` or `Sep 2025`. The format is kept, because every row needs it. */
function monthText(date: Date, locale: string): string {
  if (months?.locale !== locale) {
    const format = new Intl.DateTimeFormat(locale, {
      year: "numeric",
      month: locale === "en" ? "short" : "long",
    });
    months = { locale, format };
  }
  const text = months.format.format(date);
  return locale === "zh-CN" ? text.replace(/\d(?=[年月])|年(?=\d)/g, "$& ") : text;
}

/** `Today`, `Aug 2` or `Sep 2025`. */
export function shortDate(date: Date, { t, day, locale }: Translator): string {
  const today = now();
  const age = dayNumber(today) - dayNumber(date);
  if (age === 0) return t("command-bar.today");
  if (age === 1) return t("command-bar.yesterday");
  return date.getFullYear() === today.getFullYear() ? day(date) : monthText(date, locale);
}

/** `Today, 10:42` or `Sep 3, 2025, 18:30`. */
export function fullDate(date: Date, { t, day, time }: Translator): string {
  const age = dayNumber(now()) - dayNumber(date);
  if (age === 0) return t("command-bar.todayAt", { time: time(date) });
  if (age === 1) return t("command-bar.yesterdayAt", { time: time(date) });
  return t("command-bar.dateAt", { day: day(date, true), time: time(date) });
}
