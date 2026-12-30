import { type Described, describe } from "./available";
import { ignoreHeldKey } from "./button";
import { Spinner } from "./progress";
import css from "./switch.module.css";

interface Props extends Described {
  /** For a `<label htmlFor>`: a click on the text then changes it too. */
  id?: string;
  checked: boolean;
  /** Takes effect at once, without a button to confirm. */
  onChange: (checked: boolean) => void;
  /** Name for screen readers, where no `<label>` stands beside it. */
  label?: string;
  /** The change is still going on, and there is no other one until it is done. */
  busy?: boolean;
}

export function Switch(props: Props) {
  const { id, checked, onChange, label, disabled, busy } = props;
  return (
    <button
      id={id}
      type="button"
      role="switch"
      className={css.switch}
      aria-checked={checked}
      aria-label={label}
      aria-busy={busy || undefined}
      {...describe(props)}
      onKeyDown={ignoreHeldKey}
      onClick={() => !disabled && !busy && onChange(!checked)}
    >
      <span className={css.thumb}>{busy && <Spinner size={12} />}</span>
    </button>
  );
}
