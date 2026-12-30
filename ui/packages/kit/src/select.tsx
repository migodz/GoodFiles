import { CaretUpDown } from "@phosphor-icons/react";
import { type Described, describe } from "./available";
import type { Option } from "./choice";
import { Menu } from "./menu";
import { Opener } from "./opener";
import css from "./select.module.css";

interface Props<T extends string> extends Described {
  label: string;
  options: readonly Option<T>[];
  value: T;
  onChange: (value: T) => void;
  width?: number;
  /** The lower one stands in a row of settings. */
  size?: "small" | "normal";
}

/** One of many choices. Up to four are better shown side by side, see `Segmented`. */
export function Select<T extends string>(props: Props<T>) {
  const { label, options, value, onChange, width, size = "normal" } = props;
  const chosen = options.find((option) => option.value === value);
  return (
    <Opener
      kind="listbox"
      content={({ anchor, byKey, onClose }) => (
        <Menu
          list
          label={label}
          anchor={anchor}
          start="chosen"
          byKey={byKey}
          onClose={onClose}
          entries={options.map((option) => ({
            id: option.value,
            label: option.label,
            icon: option.icon,
            disabled: option.disabled,
            reason: option.reason,
            checked: option.value === value,
            onSelect: () => option.value !== value && onChange(option.value),
          }))}
        />
      )}
    >
      {(trigger) => (
        <button
          type="button"
          // biome-ignore lint/a11y/useAriaPropsForRole: the trigger says whether it is open
          role="combobox"
          className={css.select}
          data-size={size}
          aria-label={label}
          style={{ width }}
          {...describe(props)}
          {...trigger}
        >
          <span className={css.value}>{chosen?.label}</span>
          <CaretUpDown className={css.caret} size={14} aria-hidden />
        </button>
      )}
    </Opener>
  );
}
