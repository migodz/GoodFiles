import css from "./keys.module.css";

const SIGNS: Record<string, string> = {
  Up: "↑",
  Down: "↓",
  Left: "←",
  Right: "→",
  PageUp: "Page Up",
  PageDown: "Page Down",
  "-": "−",
};
const keysOf = (shortcut: string) => shortcut.split(/\+(?!$)/).map((key) => SIGNS[key] ?? key);

/** Plain text, as in menus and tooltips. Several can be given as `Ctrl+K / F3`. */
export const keysText = (shortcuts: string): string =>
  shortcuts
    .split(" / ")
    .map((each) => keysOf(each).join(" "))
    .join(" / ");

/** A keyboard shortcut such as `Ctrl+K`, one cap per key. */
export function Keys({ shortcut }: { shortcut: string }) {
  return (
    <kbd className={css.keys}>
      {keysOf(shortcut).map((key) => (
        <span key={key} className={css.key}>
          {key}
        </span>
      ))}
    </kbd>
  );
}
