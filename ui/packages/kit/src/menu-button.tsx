import { CaretDown } from "@phosphor-icons/react";
import type { ComponentProps, ReactNode } from "react";
import { Button } from "./button";
import { Menu, type MenuEntry } from "./menu";
import css from "./menu-button.module.css";
import { Opener, type Trigger } from "./opener";
import { tip } from "./tooltip";

interface Props {
  /** Names the menu. */
  label: string;
  entries: readonly MenuEntry[];
  align?: "start" | "end";
  /** The button, which passes on the properties that it is given. */
  children: (trigger: Trigger) => ReactNode;
}

/** `<MenuButton …>{(trigger) => <IconButton icon={Plus} label={…} {...trigger} />}</MenuButton>` */
export function MenuButton({ label, entries, align = "end", children }: Props) {
  return (
    <Opener
      kind="menu"
      content={({ anchor, byKey, onClose }) => (
        <Menu
          label={label}
          entries={entries}
          anchor={anchor}
          align={align}
          start={byKey ? "first" : undefined}
          byKey={byKey}
          onClose={onClose}
        />
      )}
    >
      {children}
    </Opener>
  );
}

type SplitProps = ComponentProps<typeof Button> & {
  /** Names the second part and its menu, for example `More ways to save`. */
  menuLabel: string;
  entries: readonly MenuEntry[];
};

/** An action, and beside it a menu with other ways to do the same. */
export function SplitButton({ menuLabel, entries, ...button }: SplitProps) {
  const { variant = "secondary", size = "normal", disabled, reason } = button;
  return (
    <span className={css.split} data-variant={variant}>
      <Button {...button} />
      <span className={css.line} />
      <MenuButton label={menuLabel} entries={entries}>
        {(trigger) => (
          <Button
            variant={variant}
            size={size}
            disabled={disabled}
            reason={reason}
            aria-label={menuLabel}
            {...tip(menuLabel)}
            {...trigger}
          >
            <CaretDown size={12} weight="bold" aria-hidden />
          </Button>
        )}
      </MenuButton>
    </span>
  );
}
