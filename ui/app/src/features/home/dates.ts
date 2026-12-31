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

/** Tells every midnight which day it is now. Returns how to stop it. */
export function watchDay(changed: (day: number) => void): () => void {
  let timer: ReturnType<typeof setTimeout>;
  const wait = () => {
    const time = now();
    const midnight = new Date(time.getFullYear(), time.getMonth(), time.getDate() + 1);
    timer = setTimeout(
      () => {
        changed(dayNumber(now()));
        // The clock may have been put back, and midnight is still to come.
        wait();
      },
      +midnight - +time + 50,
    );
  };
  wait();
  return () => clearTimeout(timer);
}

/** The current day as a number. Draws again at midnight, when today becomes yesterday. */
export function useToday(): number {
  const [today, setToday] = useState(() => dayNumber(now()));
  useEffect(() => watchDay(setToday), []);
  return today;
}
