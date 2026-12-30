import { ignoreHeldKey } from "./button";
import css from "./switch.module.css";

interface Props {
  /** For a `<label htmlFor>`: a click on the text then changes it too. */
  id?: string;
  checked: boolean;
  /** Takes effect at once, without a button to confirm. */
  onChange: (checked: boolean) => void;
  /** Name for screen readers, where no `<label>` stands beside it. */
  label?: string;
  disabled?: boolean;
}

export function Switch({ id, checked, onChange, label, disabled }: Props) {
  return (
    <button
      id={id}
      type="button"
      role="switch"
      className={css.switch}
      aria-checked={checked}
      aria-label={label}
      aria-disabled={disabled || undefined}
      onKeyDown={ignoreHeldKey}
      onClick={() => !disabled && onChange(!checked)}
    >
      <span className={css.thumb} />
    </button>
  );
}
