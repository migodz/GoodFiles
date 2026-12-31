import type { ReactNode } from "react";
import { useText } from "../../core/environment";
import css from "./rows.module.css";

interface Props {
  label: string;
  /** `undefined` while it is still being read, which shows after a moment. */
  children: ReactNode | undefined;
  /** At the right end. */
  action?: ReactNode;
  /** Of what the label names, when it can be pressed. */
  htmlFor?: string;
}

export function Row({ label, children, action, htmlFor }: Props) {
  return (
    <div className={css.row}>
      {htmlFor ? (
        <label className={css.label} htmlFor={htmlFor}>
          {label}
        </label>
      ) : (
        <span className={css.label}>{label}</span>
      )}
      <span className={css.value}>{children === undefined ? <Waiting /> : children}</span>
      {action}
    </div>
  );
}

/** Below the value of the row before it. */
export const Note = ({ children }: { children: ReactNode }) => (
  <p className={css.note}>{children}</p>
);

/** Stands for a value that takes longer than a moment. */
export const Waiting = () => <span className={css.waiting} />;

export const Line = () => <hr className={css.line} />;

/** The day and the time to the minute. */
export function useMoment(): (ms: number) => string {
  const { t, day, time } = useText();
  return (ms) => {
    const date = new Date(ms);
    return t("properties.moment", { date: day(date, true), time: time(date) });
  };
}
