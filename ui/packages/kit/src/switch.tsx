import { ignoreHeldKey } from "./button";
import { Spinner } from "./progress";
import css from "./switch.module.css";
import { tip } from "./tooltip";

interface Props {
  /** For a `<label htmlFor>`: a click on the text then changes it too. */
  id?: string;
  checked: boolean;
  /** Takes effect at once, without a button to confirm. */
  onChange: (checked: boolean) => void;
  /** Name for screen readers, where no `<label>` stands beside it. */
  label?: string;
  /** `id` of the explanation. */
  describedBy?: string;
  disabled?: boolean;
  /** Why it is not available. */
  reason?: string | undefined;
  /** The change is still going on, and there is no other one until it is done. */
  busy?: boolean;
}

export function Switch(props: Props) {
  const { id, checked, onChange, label, describedBy, disabled, reason, busy } = props;
  return (
    <button
      id={id}
      type="button"
      role="switch"
      className={css.switch}
      aria-checked={checked}
      aria-label={label}
      aria-describedby={describedBy}
      aria-description={!describedBy && disabled ? reason : undefined}
      aria-disabled={disabled || undefined}
      aria-busy={busy || undefined}
      {...tip(disabled ? reason : undefined)}
      onKeyDown={ignoreHeldKey}
      onClick={() => !disabled && !busy && onChange(!checked)}
    >
      <span className={css.thumb}>{busy && <Spinner size={12} />}</span>
    </button>
  );
}
