import tokens from "@goodfiles/tokens/tokens.json";
import { useText } from "../../core/environment";
import { choices } from "./entries";
import lake from "./lake.jpg";
import { PictureChoice } from "./picture-choice";
import { useChoices } from "./rows";
import css from "./theme-picker.module.css";

const NAME = "settings.appearance.theme";

export function ThemePicker() {
  const { t } = useText();
  const themes = useChoices(NAME, choices[NAME]).map(({ value, label }) => ({
    value,
    label,
    picture:
      value === "system" ? (
        <>
          <Picture theme="light" half />
          <Picture theme="dark" half />
        </>
      ) : (
        <Picture theme={value} />
      ),
  }));
  return (
    <PictureChoice
      name={NAME}
      title={t(`${NAME}.title`)}
      setting="settings.theme"
      choices={themes}
      height={126}
      gap={20}
    />
  );
}

const colors = [
  "surface-sidebar",
  "surface-content",
  "surface-raised",
  "text-primary",
  "text-tertiary",
  "folder-icon-back-top",
  "ring",
] as const;

/** Colours of a theme, whichever is in use. */
const paint = (theme: "light" | "dark") =>
  Object.fromEntries(colors.map((name) => [`--${name}`, tokens.color[name][theme]]));

/** Widths of the lines that stand for text. */
const PLACES = [26, 20, 30, 22, 26];
const FILES = [46, 34, 52, 28];

/** The window in small, in the colours of that theme. */
export function Picture({ theme, half }: { theme: "light" | "dark"; half?: boolean }) {
  return (
    <span className={css.picture} data-half={half && theme} style={paint(theme)} aria-hidden="true">
      <span className={css.sidebar}>
        {PLACES.map((width, i) => (
          // biome-ignore lint/suspicious/noArrayIndexKey: the lines never change
          <span key={i} className={css.line} style={{ width }} />
        ))}
      </span>
      <span className={css.content}>
        <span className={css.title} />
        {FILES.map((width) => (
          <span key={width} className={css.file}>
            <span className={css.icon} />
            <span className={css.line} style={{ width }} />
          </span>
        ))}
      </span>
      <span className={css.preview}>
        <img src={lake} alt="" />
      </span>
    </span>
  );
}
