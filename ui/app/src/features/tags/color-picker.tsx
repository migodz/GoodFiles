import type { TagColor } from "@goodfiles/contracts";
import { tip } from "@goodfiles/kit";
import { Check } from "@phosphor-icons/react";
import type { KeyboardEvent } from "react";
import { useText } from "../../core/environment";
import css from "./color-picker.module.css";
import { COLORS } from "./names";

interface Props {
  value: TagColor;
  onChange: (color: TagColor) => void;
}

/** One stop for the Tab key; the arrow keys choose. */
export function ColorPicker({ value, onChange }: Props) {
  const { t } = useText();
  const onKeyDown = (event: KeyboardEvent<HTMLElement>) => {
    const by = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[event.key];
    if (!by || event.altKey || event.ctrlKey) return;
    event.preventDefault();
    const at = COLORS.findIndex(({ color }) => color === value);
    const to = (at + by + COLORS.length) % COLORS.length;
    onChange(COLORS[to]?.color ?? value);
    event.currentTarget.querySelectorAll("button")[to]?.focus();
  };
  return (
    <div
      role="radiogroup"
      aria-label={t("tags.color")}
      className={css.colors}
      onKeyDown={onKeyDown}
    >
      {COLORS.map(({ color, label }) => {
        const chosen = color === value;
        return (
          <button
            key={color}
            type="button"
            role="radio"
            aria-checked={chosen}
            aria-label={t(label)}
            {...tip(t(label))}
            tabIndex={chosen ? 0 : -1}
            data-color={color}
            onClick={() => onChange(color)}
          >
            {chosen && <Check size={14} weight="bold" aria-hidden />}
          </button>
        );
      })}
    </div>
  );
}
