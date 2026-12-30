import { DotsThree } from "@phosphor-icons/react";
import css from "./progress.module.css";

interface Props {
  /** From 0 to 1, `null` when the length of the work is not known. */
  value: number | null;
  state?: "running" | "paused" | "failed";
  /** Leave it out when the text beside the bar says it all. */
  label?: string;
}

/** Fills the width that it is given. */
export function ProgressBar({ value, state = "running", label }: Props) {
  const known = value === null ? null : Math.min(Math.max(value, 0), 1);
  return (
    <span
      className={css.bar}
      data-state={state}
      data-unknown={known === null || undefined}
      {...(label === undefined
        ? { "aria-hidden": true }
        : {
            role: "progressbar",
            "aria-label": label,
            "aria-valuemin": 0,
            "aria-valuemax": 100,
            "aria-valuenow": known === null ? undefined : Math.floor(known * 100),
          })}
    >
      <span className={css.fill} style={known === null ? undefined : { scale: `${known} 1` }} />
    </span>
  );
}

/** How full a drive is, from 0 to 1. Turns red when less than a tenth is free. */
export function CapacityBar({ used, label }: { used: number; label: string }) {
  return (
    <span
      role="meter"
      className={`${css.bar} ${css.capacity}`}
      data-state={used > 0.9 ? "failed" : undefined}
      aria-label={label}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={Math.round(used * 100)}
    >
      <span className={css.fill} style={{ scale: `${Math.min(Math.max(used, 0), 1)} 1` }} />
    </span>
  );
}

/** Stands in the place of an icon while something small is going on. */
export function Spinner({ size = 14 }: { size?: number }) {
  return (
    <span aria-hidden="true" className={css.spinner} style={{ width: size, height: size }}>
      <span className={css.ring} />
      <DotsThree className={css.still} size={size} weight="bold" />
    </span>
  );
}
