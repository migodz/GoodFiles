import type { Icon } from "@phosphor-icons/react";
import type { ButtonHTMLAttributes, KeyboardEvent, MouseEvent, ReactNode } from "react";
import { type Described, describe } from "./available";
import css from "./button.module.css";
import { Spinner } from "./progress";
import { tip } from "./tooltip";

interface Native
  extends Described,
    Omit<ButtonHTMLAttributes<HTMLButtonElement>, "children" | "className" | "disabled"> {}

/** A key that is still held from the page before does not press what appears under it. */
export const ignoreHeldKey = (event: KeyboardEvent) => {
  if (event.repeat && (event.key === "Enter" || event.key === " ")) event.preventDefault();
};

/** What every button does while it is not available. The hint is for one without a text. */
function pressable(props: Native, hint?: string, keys?: string) {
  const { describedBy, disabled, reason, onClick, onKeyDown, ...rest } = props;
  return {
    ...rest,
    type: rest.type ?? "button",
    ...describe({ describedBy, disabled, reason }),
    ...(hint && !(disabled && reason) ? tip(hint, { keys }) : null),
    onKeyDown: (event: KeyboardEvent<HTMLButtonElement>) => {
      ignoreHeldKey(event);
      onKeyDown?.(event);
    },
    // Also keeps it from submitting a form.
    onClick: (event: MouseEvent<HTMLButtonElement>) =>
      disabled || rest["aria-busy"] ? event.preventDefault() : onClick?.(event),
  };
}

type ButtonProps = Native & {
  /** One primary button per view. */
  variant?: "primary" | "secondary" | "ghost" | "danger";
  /** Small ones stand within a line of text, compact ones in panels, large ones in dialogs. */
  size?: "small" | "compact" | "normal" | "large";
  /** Red text, for a secondary or quiet one that deletes or clears something. */
  destructive?: boolean;
  /** Receives the keyboard when it moves to the page. */
  "data-page-focus"?: boolean | undefined;
  children: ReactNode;
  icon?: Icon;
  /** What it started is still going on. After a while, a ring takes the place of the icon or text. */
  busy?: boolean;
};

export function Button(props: ButtonProps) {
  const { icon: Glyph, busy, variant = "secondary", size = "normal", children, ...more } = props;
  const { destructive, ...rest } = more;
  return (
    <button
      {...pressable({ ...rest, "aria-busy": busy || undefined })}
      data-destructive={destructive || undefined}
      data-danger={variant === "danger" || undefined}
      className={`${css.button} ${css[variant]} ${css[size]} ${Glyph ? css.withIcon : ""}`}
    >
      {Glyph && (
        <span className={css.glyph}>
          <Glyph size={16} aria-hidden />
          {busy && <Spinner />}
        </span>
      )}
      {!Glyph && busy ? (
        <span className={css.glyph}>
          <span className={css.covered}>{children}</span>
          <Spinner />
        </span>
      ) : (
        children
      )}
    </button>
  );
}

type IconButtonProps = Native & {
  icon: Icon;
  /** Read by screen readers, and shown as the tooltip. */
  label: string;
  /** Shown in the tooltip, for example `Ctrl+N`. */
  shortcut?: string | undefined;
  size?: number;
  /** Something is in effect behind it, for example a filter. */
  marked?: boolean;
};

export function IconButton(props: IconButtonProps) {
  const { icon: Glyph, label, shortcut, size = 17, marked, ...rest } = props;
  return (
    <button {...pressable(rest, label, shortcut)} className={css.icon} aria-label={label}>
      <Glyph size={size} aria-hidden />
      {marked && <span className={css.dot} />}
    </button>
  );
}
