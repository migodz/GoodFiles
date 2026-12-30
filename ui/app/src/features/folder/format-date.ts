import type { Translator } from "@goodfiles/i18n";
import { now } from "../../core/params";

const dayNumber = (d: Date) => Date.UTC(d.getFullYear(), d.getMonth(), d.getDate()) / 86_400_000;

/** Short date for lists: the time for today and yesterday, the year only when it differs. */
export function formatDate(date: Date, { t, time, day }: Translator): string {
  const today = now();
  const age = dayNumber(today) - dayNumber(date);
  if (age === 0) return t("folder.today", { time: time(date) });
  if (age === 1) return t("folder.yesterday", { time: time(date) });
  return day(date, date.getFullYear() !== today.getFullYear());
}
