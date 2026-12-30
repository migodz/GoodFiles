import type { Icon } from "@phosphor-icons/react";
import type { ButtonHTMLAttributes, KeyboardEvent, MouseEvent, ReactNode } from "react";
import css from "./button.module.css";
import { Spinner } from "./progress";

interface Native
  extends Omit<ButtonHTMLAttributes<HTMLButtonElement>, "children" | "className" | "disabled"> {
  /** It does nothing, but can still be reached with the keyboard, to learn why. */
  disabled?: boolean | undefined;
  /** Why it is not available. */
  reason?: string | undefined;
}

/** A key that is still held from the page before does not press what appears under it. */
export const ignoreHeldKey = (event: KeyboardEvent) => {
  if (event.repeat && event.key === "Enter") event.preventDefault();
};

/** What every button does while it is not available. */
function pressable({ disabled, reason, onClick, onKeyDown, ...rest }: Native) {
  return {
    ...rest,
    type: rest.type ?? "button",
    "aria-disabled": disabled || undefined,
    "aria-description": disabled ? reason : undefined,
    title: (disabled && reason) || rest.title,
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
  /** Small ones stand within a line of text, large ones in dialogs. */
  size?: "small" | "normal" | "large";
  /** Receives the keyboard when it moves to the page. */
  "data-page-focus"?: boolean | undefined;
  children: ReactNode;
} & (
    | {
        icon: Icon;
        /** What it started is still going on. A ring takes the place of the icon after a while. */
        busy?: boolean;
      }
    | { icon?: undefined; busy?: never }
  );

export function Button(props: ButtonProps) {
  const { icon: Glyph, busy, variant = "secondary", size = "normal", children, ...rest } = props;
  return (
    <button
      {...pressable({ ...rest, "aria-busy": busy || undefined })}
      className={`${css.button} ${css[variant]} ${css[size]} ${Glyph ? css.withIcon : ""}`}
    >
      {Glyph && (
        <span className={css.glyph}>
          <Glyph size={16} aria-hidden />
          {busy && <Spinner />}
        </span>
      )}
      {children}
    </button>
  );
}

type IconButtonProps = Native & {
  icon: Icon;
  /** Read by screen readers and shown as the tooltip. */
  label: string;
  size?: number;
  /** Something is in effect behind it, for example a filter. */
  marked?: boolean;
};

export function IconButton({ icon: Glyph, label, size = 17, marked, ...rest }: IconButtonProps) {
  return (
    <button {...pressable({ title: label, ...rest })} className={css.icon} aria-label={label}>
      <Glyph size={size} aria-hidden />
      {marked && <span className={css.dot} />}
    </button>
  );
}
