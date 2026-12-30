import { tip } from "@goodfiles/kit";
import { useText } from "../../core/environment";
import { useLocations } from "../../core/locations";
import css from "./path-text.module.css";
import { lastSteps, pathSteps, shortSteps } from "./paths";

interface PathProps {
  path: string;
  /** The last two folders alone. */
  short?: boolean;
  /** Without it, the drive is left out when folders follow. */
  withDrive?: boolean;
}

/** Where something is, for example `Data (D:) / Work / … / Album`, or shorter `Work / Album`. */
export function PathText({ path, short = false, withDrive = true }: PathProps) {
  const locations = useLocations((state) => state.items);
  const steps = pathSteps(path, locations);
  const shown = withDrive || steps.length < 2 ? steps : steps.slice(1);
  const all = short ? lastSteps(steps) : shortSteps(shown);
  const start = all.slice(0, -2);
  return (
    <span className={css.path} {...tip(path)}>
      {/* The beginning gives way first: the last folders say most. */}
      {start.length > 0 && <span className={css.start}>{`${start.join(" / ")} / `}</span>}
      <span className={css.end}>{all.slice(-2).join(" / ")}</span>
    </span>
  );
}

/** For text that is read out or put into a sentence: the name of the folder itself. */
export function useFolderLabel(path: string): string {
  const locations = useLocations((state) => state.items);
  return pathSteps(path, locations).at(-1) ?? path;
}

/** `Today, 10:42` for the last two days, then the day, with the year when it differs. */
export function useListDate(): (ms: number, now: Date) => string {
  const { t, time, day } = useText();
  return (ms, now) => {
    const date = new Date(ms);
    const number = (d: Date) => Date.UTC(d.getFullYear(), d.getMonth(), d.getDate()) / 86_400_000;
    const age = number(now) - number(date);
    if (age === 0) return t("operations.todayAt", { time: time(date) });
    if (age === 1) return t("operations.yesterdayAt", { time: time(date) });
    return day(date, age < 0 || date.getFullYear() !== now.getFullYear());
  };
}
