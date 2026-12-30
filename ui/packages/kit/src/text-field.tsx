import { type Icon, WarningCircle, X } from "@phosphor-icons/react";
import {
  type InputHTMLAttributes,
  type KeyboardEvent,
  type ReactNode,
  type Ref,
  useId,
  useRef,
} from "react";
import { ignoreHeldKey } from "./button";
import css from "./text-field.module.css";

type Native = Omit<
  InputHTMLAttributes<HTMLInputElement>,
  "value" | "onChange" | "onSubmit" | "className" | "size"
>;

interface Props extends Native {
  ref?: Ref<HTMLInputElement>;
  value: string;
  /** With every change, also while an input method is composing. */
  onChange: (value: string) => void;
  /** Stands above the field. */
  label: string;
  /** For screen readers only, when what stands around the field already says it. */
  hideLabel?: boolean;
  icon?: Icon;
  /** Takes the place of the hint, and marks the field. */
  error?: string | undefined;
  hint?: ReactNode;
  /** Shows a button that empties the field, with this name. */
  clearLabel?: string;
  /** At the right end, such as a button that shows a password. */
  end?: ReactNode;
  /** The lower one searches a page or a panel. */
  size?: "compact" | "normal";
  /** Enter, but not the one that ends the composition of an input method. */
  onSubmit?: () => void;
}

export function TextField(props: Props) {
  const {
    value,
    onChange,
    label,
    hideLabel,
    icon: Glyph,
    error,
    hint,
    clearLabel,
    end,
    size = "normal",
    ...more
  } = props;
  const { onSubmit, onKeyDown, disabled = false, ...rest } = more;
  const ownId = useId();
  const id = rest.id ?? ownId;
  const box = useRef<HTMLDivElement>(null);
  const fixed = disabled || rest.readOnly;
  const note = error ?? hint;
  const keyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    onKeyDown?.(event);
    if (event.defaultPrevented || event.key !== "Enter") return;
    // Neither its own action nor that of a form around it.
    if (disabled) event.preventDefault();
    if (!onSubmit || disabled) return;
    if (event.nativeEvent.isComposing || event.repeat) return;
    event.preventDefault();
    onSubmit();
  };
  return (
    <div className={css.field}>
      {!hideLabel && (
        <label className={css.label} htmlFor={id}>
          {label}
        </label>
      )}
      <div
        ref={box}
        className={css.box}
        data-size={size}
        data-error={error !== undefined || undefined}
      >
        {Glyph && <Glyph className={css.icon} size={size === "compact" ? 15 : 16} aria-hidden />}
        <input
          type="text"
          autoComplete="off"
          spellCheck={false}
          {...rest}
          id={id}
          readOnly={fixed}
          aria-disabled={disabled || undefined}
          className={css.input}
          value={value}
          aria-label={hideLabel ? label : undefined}
          aria-invalid={error !== undefined || undefined}
          aria-describedby={note ? `${id}-note` : undefined}
          onChange={(event) => onChange(event.target.value)}
          onKeyDown={keyDown}
        />
        {clearLabel && value !== "" && !fixed && (
          <button
            type="button"
            className={css.clear}
            aria-label={clearLabel}
            onKeyDown={ignoreHeldKey}
            // The field does not lose the keyboard, not even for a moment.
            onMouseDown={(event) => event.preventDefault()}
            onClick={() => {
              onChange("");
              // The button goes, and the field goes on.
              box.current?.querySelector("input")?.focus();
            }}
          >
            <X size={12} aria-hidden />
          </button>
        )}
        {end && <span className={css.end}>{end}</span>}
      </div>
      {note && (
        <p id={`${id}-note`} className={css.note} role={error ? "alert" : undefined}>
          {error !== undefined && <WarningCircle size={14} aria-hidden />}
          {note}
        </p>
      )}
    </div>
  );
}
