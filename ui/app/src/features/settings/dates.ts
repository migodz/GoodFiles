import type { Translator } from "@goodfiles/i18n";
import { now } from "../../core/params";

const MINUTE = 60_000;
const dayNumber = (d: Date) => Date.UTC(d.getFullYear(), d.getMonth(), d.getDate()) / 86_400_000;
const daysSince = (date: Date) => dayNumber(now()) - dayNumber(date);
const inOtherYear = (date: Date) => date.getFullYear() !== now().getFullYear();

/** Within a sentence: `2 minutes ago`, `yesterday at 10:42 AM` or `Dec 28`. */
export function agoText(date: Date, { t, time, day }: Translator): string {
  const minutes = Math.floor((now().getTime() - date.getTime()) / MINUTE);
  // The clock of a server can be a little ahead.
  if (minutes < 1 && minutes > -5) return t("settings.time.justNow");
  if (minutes > 0 && minutes < 60) return t("settings.time.minutesAgo", { count: minutes });
  const days = daysSince(date);
  if (days === 0 && minutes > 0) {
    return t("settings.time.hoursAgo", { count: Math.floor(minutes / 60) });
  }
  if (days === 1) return t("settings.time.yesterdayInline", { time: time(date) });
  return day(date, inOtherYear(date));
}

/** Within a sentence: `today at 10:42 AM`, `yesterday at 10:42 AM` or `Dec 22, 1:45 PM`. */
export function momentInline(date: Date, text: Translator): string {
  const days = daysSince(date);
  const time = text.time(date);
  if (days === 0) return text.t("settings.time.todayInline", { time });
  if (days === 1) return text.t("settings.time.yesterdayInline", { time });
  return momentText(date, text);
}

/** `Today, 10:42` or `Dec 22, 1:45 PM`. */
export function momentText(date: Date, { t, time, day }: Translator): string {
  const days = daysSince(date);
  if (days === 0) return t("settings.time.today", { time: time(date) });
  if (days === 1) return t("settings.time.yesterday", { time: time(date) });
  return t("settings.time.other", { day: day(date, inOtherYear(date)), time: time(date) });
}
