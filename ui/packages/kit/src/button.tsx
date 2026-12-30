import type { Icon } from "@phosphor-icons/react";
import type { ButtonHTMLAttributes, KeyboardEvent, ReactNode } from "react";
import css from "./button.module.css";

type Native = Omit<ButtonHTMLAttributes<HTMLButtonElement>, "children" | "className">;

/** A key that is still held from the page before does not press what appears under it. */
export const ignoreHeldKey = (event: KeyboardEvent) => {
  if (event.repeat && event.key === "Enter") event.preventDefault();
};

interface ButtonProps extends Native {
  icon?: Icon;
  /** One primary button per view. */
  variant?: "primary" | "secondary" | "ghost" | "danger";
  /** Small ones stand within a line of text. */
  size?: "small" | "normal";
  /** Receives the keyboard when it moves to the page. */
  "data-page-focus"?: boolean | undefined;
  children: ReactNode;
}

export function Button(props: ButtonProps) {
  const { icon: Glyph, variant = "secondary", size = "normal", children, ...rest } = props;
  return (
    <button
      type="button"
      className={`${css.button} ${css[variant]} ${css[size]}`}
      onKeyDown={ignoreHeldKey}
      {...rest}
    >
      {Glyph && <Glyph size={16} aria-hidden />}
      {children}
    </button>
  );
}

interface IconButtonProps extends Native {
  icon: Icon;
  /** Read by screen readers and shown as the tooltip. */
  label: string;
  size?: number;
}

export function IconButton({ icon: Glyph, label, size = 17, ...rest }: IconButtonProps) {
  return (
    <button
      type="button"
      className={css.icon}
      aria-label={label}
      title={label}
      onKeyDown={ignoreHeldKey}
      {...rest}
    >
      <Glyph size={size} aria-hidden />
    </button>
  );
}
