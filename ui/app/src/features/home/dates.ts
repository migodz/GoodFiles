import type { Translator } from "@goodfiles/i18n";
import { useEffect, useState } from "react";
import { now } from "../../core/params";

/** Days since 1970 by the calendar here, so that a change of the clock does not matter. */
export const dayNumber = (d: Date): number =>
  Date.UTC(d.getFullYear(), d.getMonth(), d.getDate()) / 86_400_000;

/** `today at 10:42`, `Dec 28` or `Dec 28, 2025`, inside a sentence. */
export function inlineDate(date: Date, { t, time, day }: Translator): string {
  const today = now();
  const age = dayNumber(today) - dayNumber(date);
  if (age === 0) return t("home.todayAt", { time: time(date) });
  if (age === 1) return t("home.yesterdayAt", { time: time(date) });
  return day(date, date.getFullYear() !== today.getFullYear());
}

/** The current day as a number. Draws again at midnight, when today becomes yesterday. */
export function useToday(): number {
  const [today, setToday] = useState(() => dayNumber(now()));
  // biome-ignore lint/correctness/useExhaustiveDependencies: waits for the next midnight each time
  useEffect(() => {
    const time = now();
    const midnight = new Date(time.getFullYear(), time.getMonth(), time.getDate() + 1);
    const timer = setTimeout(() => setToday(dayNumber(now())), +midnight - +time + 50);
    return () => clearTimeout(timer);
  }, [today]);
  return today;
}
