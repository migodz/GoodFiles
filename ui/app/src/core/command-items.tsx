// Buttons and menu entries that run a command. Name, icon and shortcut come from the command,
// so that they are the same everywhere.
import type { Translator } from "@goodfiles/i18n";
import { IconButton, type MenuAction, type MenuEntry, tip } from "@goodfiles/kit";
import type { ComponentProps } from "react";
import { findCommand, runCommand, shortcutsOf, useCommandEnabled } from "./commands";
import { useText } from "./environment";

type Text = Translator["t"];

/** `folder.refresh` is named by the message `folder.command.refresh`. */
export const commandTitle = (id: string, t: Text): string => t(id.replace(".", ".command."));

const shortcutOf = (id: string) => {
  const command = findCommand(id);
  return command && shortcutsOf(command)[0];
};

export const commandTip = (id: string, t: Text) =>
  tip(commandTitle(id, t), { keys: shortcutOf(id) });

interface ButtonProps
  extends Omit<ComponentProps<typeof IconButton>, "icon" | "label" | "shortcut" | "onClick"> {
  command: string;
}

/** An icon that runs a command, and follows whether it can run now. */
export function CommandButton({ command: id, disabled = false, ...rest }: ButtonProps) {
  const { t } = useText();
  const icon = findCommand(id)?.icon;
  const enabled = useCommandEnabled(id);
  if (!icon) return null;
  return (
    <IconButton
      icon={icon}
      label={commandTitle(id, t)}
      shortcut={shortcutOf(id)}
      disabled={disabled || !enabled}
      onClick={() => runCommand(id)}
      {...rest}
    />
  );
}

/** For one command. `change` sets what is different here, such as a shorter label. */
export function commandEntry(id: string, t: Text, change: Partial<MenuAction> = {}): MenuAction {
  const command = findCommand(id);
  return {
    id,
    label: commandTitle(id, t),
    icon: command?.icon,
    shortcut: shortcutOf(id),
    disabled: command?.enabled?.() === false || !command,
    danger: false,
    onSelect: () => void runCommand(id),
    ...change,
  };
}

/** Leaves out dividers and headings that have nothing to stand between or above. */
export function tidyEntries(entries: readonly (MenuEntry | null | false)[]): MenuEntry[] {
  const kept: MenuEntry[] = [];
  for (const entry of [...entries, "divider" as const]) {
    if (!entry) continue;
    if (entry === "divider") {
      while (typeof kept.at(-1) === "object" && "heading" in (kept.at(-1) as object)) kept.pop();
      if (kept.length === 0 || kept.at(-1) === "divider") continue;
    }
    kept.push(entry);
  }
  return kept.at(-1) === "divider" ? kept.slice(0, -1) : kept;
}
