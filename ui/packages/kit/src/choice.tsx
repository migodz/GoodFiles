import {
  CheckSquare,
  Circle,
  type Icon,
  MinusSquare,
  RadioButton,
  Square,
} from "@phosphor-icons/react";
import { type ReactNode, useId } from "react";
import css from "./choice.module.css";

interface MarkProps {
  icon: Icon;
  on: boolean;
}

/** Changes at once: whoever goes through a long list does not wait for each of them. */
const Mark = ({ icon: Glyph, on }: MarkProps) => (
  <Glyph
    className={css.mark}
    data-on={on || undefined}
    size={20}
    weight={on ? "fill" : "regular"}
    aria-hidden
  />
);

interface CheckboxProps {
  checked: boolean;
  /** Some of what it stands for is chosen. A press then chooses all. */
  mixed?: boolean;
  onChange: (checked: boolean) => void;
  disabled?: boolean;
  /** The text beside it, or `label` when there is none. */
  children?: ReactNode;
  label?: string;
  /** `id` of a text elsewhere that names it, in place of `label`. */
  labelledBy?: string;
  /** `id` of an explanation beside it. */
  describedBy?: string;
  /** -1 in a list that is one stop for Tab, for all but one of them. */
  tabIndex?: number;
}

export function Checkbox({
  checked,
  mixed = false,
  onChange,
  disabled,
  children,
  label,
  labelledBy,
  describedBy,
  tabIndex,
}: CheckboxProps) {
  const glyph = mixed ? MinusSquare : checked ? CheckSquare : Square;
  return (
    <label className={css.choice}>
      <input
        type="checkbox"
        className={css.input}
        checked={checked && !mixed}
        aria-disabled={disabled || undefined}
        aria-label={label}
        aria-labelledby={labelledBy}
        aria-describedby={describedBy}
        tabIndex={tabIndex}
        ref={(element) => {
          if (element) element.indeterminate = mixed;
        }}
        onChange={(event) => {
          // The browser takes it away with every press, even if nothing changes.
          event.target.indeterminate = mixed;
          if (!disabled) onChange(mixed || !checked);
        }}
      />
      <Mark icon={glyph} on={checked || mixed} />
      {children !== undefined && <span className={css.text}>{children}</span>}
    </label>
  );
}

export interface Option<T extends string> {
  value: T;
  label: string;
  /** What the choice means, for `RadioGroup`. */
  detail?: string;
  icon?: Icon;
  /** Key that chooses it, at the end of a card of `RadioGroup`. */
  hint?: string;
  disabled?: boolean;
  /** Why it is not available, for `Segmented` and `Select`. A detail says so itself. */
  reason?: string;
}

interface RadioGroupProps<T extends string> {
  /** Names the group for screen readers. */
  label: string;
  options: readonly Option<T>[];
  value: T;
  onChange: (value: T) => void;
  /** Each option on a card of its own that can be pressed anywhere. */
  cards?: boolean;
}

/** Two to four choices that need an explanation. The browser moves between them by itself. */
export function RadioGroup<T extends string>(props: RadioGroupProps<T>) {
  const { label, options, value, onChange, cards = false } = props;
  const name = useId();
  return (
    <div role="radiogroup" aria-label={label} className={css.group}>
      {options.map((option) => (
        <label key={option.value} className={`${css.choice} ${cards ? css.card : ""}`}>
          <input
            type="radio"
            className={css.input}
            name={name}
            checked={option.value === value}
            aria-disabled={option.disabled || undefined}
            onChange={() => !option.disabled && onChange(option.value)}
          />
          <Mark icon={option.value === value ? RadioButton : Circle} on={option.value === value} />
          <span className={css.text}>
            {option.label}
            {option.detail && <span className={css.detail}>{option.detail}</span>}
          </span>
          {option.hint && (
            <span className={css.hint} aria-hidden>
              {option.hint}
            </span>
          )}
        </label>
      ))}
    </div>
  );
}
