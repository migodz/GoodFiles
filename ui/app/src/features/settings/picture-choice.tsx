import type { Icon } from "@phosphor-icons/react";
import type { ReactNode } from "react";
import { setSetting, useSetting } from "../../core/settings";
import css from "./picture-choice.module.css";

interface Choice {
  value: string;
  label: string;
  icon?: Icon;
  picture: ReactNode;
}

interface Props {
  /** `id` that a search result leads to. */
  name: string;
  title: string;
  setting: string;
  choices: readonly Choice[];
  /** Height of the pictures and the space between them, in pixels. */
  height: number;
  gap: number;
}

/** A setting where every choice shows what it looks like. */
export function PictureChoice({ name, title, setting, choices, height, gap }: Props) {
  const chosen = useSetting<string>(setting);
  return (
    <section
      id={name}
      className={css.section}
      style={{ "--height": `${height}px`, "--gap": `${gap}px`, "--count": choices.length }}
      aria-labelledby={`${name}.title`}
    >
      <h3 id={`${name}.title`} className={css.heading}>
        {title}
      </h3>
      <div role="radiogroup" aria-labelledby={`${name}.title`} className={css.choices}>
        {choices.map(({ value, label, icon: Glyph, picture }) => (
          <label key={value} className={css.choice}>
            <input
              type="radio"
              name={name}
              className={css.input}
              checked={value === chosen}
              onChange={() => void setSetting(setting, value)}
            />
            <span className={css.frame} aria-hidden="true">
              {picture}
            </span>
            <span className={css.name}>
              {Glyph && <Glyph size={16} aria-hidden />}
              {label}
            </span>
          </label>
        ))}
      </div>
    </section>
  );
}
