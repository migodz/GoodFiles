import css from "./progress-line.module.css";

/** Thin bar for work whose length is not known. The text beside it says what is going on. */
export function ProgressLine() {
  return <span aria-hidden="true" className={css.line} />;
}
