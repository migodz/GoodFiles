import css from "./keys.module.css";

/** A keyboard shortcut such as `Ctrl+K`, one cap per key. */
export function Keys({ shortcut }: { shortcut: string }) {
  return (
    <kbd className={css.keys}>
      {shortcut.split("+").map((key) => (
        <span key={key} className={css.key}>
          {key}
        </span>
      ))}
    </kbd>
  );
}
