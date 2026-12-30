// The bar at the bottom for what is selected, until core provides one for every page.
import { IconButton, Menu, type MenuEntry, Opener } from "@goodfiles/kit";
import { DotsThree } from "@phosphor-icons/react";
import { commandTitle } from "../../core/command-items";
import { findCommand, runCommand, shortcutsOf, useCommandEnabled } from "../../core/commands";
import { useText } from "../../core/environment";
import css from "./action-bar.module.css";
import { KeyGroup } from "./key-group";

export interface BarAction {
  command: string;
  /** Instead of the one of the command, for a key that only the list knows. */
  shortcut?: string;
  /** Message with a shorter name. */
  label?: string;
}

interface Props {
  /** For example how many are selected. It is read out when it changes. */
  summary: string;
  /** Commands, the most important one first. */
  actions: readonly (string | BarAction)[];
  more: readonly MenuEntry[];
}

export function ActionBar({ summary, actions, more }: Props) {
  const { t } = useText();
  return (
    <div className={css.place}>
      <div className={css.bar} role="toolbar" aria-label={summary}>
        <span className={css.summary} role="status">
          {summary}
        </span>
        <span className={css.divider} />
        <KeyGroup className={css.actions}>
          {actions.map((action) => {
            const own = typeof action === "string" ? { command: action } : action;
            return <Action key={own.command} {...own} />;
          })}
          <Opener
            kind="menu"
            content={({ anchor, byKey, onClose }) => (
              <Menu
                label={t("operations.moreActions")}
                entries={more}
                anchor={anchor}
                align="end"
                start={byKey ? "first" : undefined}
                onClose={onClose}
              />
            )}
          >
            {(trigger) => (
              <IconButton icon={DotsThree} label={t("operations.moreActions")} {...trigger} />
            )}
          </Opener>
        </KeyGroup>
      </div>
    </div>
  );
}

function Action({ command: id, shortcut: own, label }: BarAction) {
  const { t } = useText();
  const enabled = useCommandEnabled(id);
  const command = findCommand(id);
  if (!command) return null;
  const { icon: Glyph } = command;
  const shortcut = own ?? shortcutsOf(command)[0];
  return (
    <button
      type="button"
      className={css.action}
      aria-disabled={!enabled || undefined}
      onClick={() => runCommand(id)}
    >
      {Glyph && <Glyph size={16} aria-hidden />}
      {label ? t(label) : commandTitle(id, t)}
      {shortcut && <span className={css.keys}>{shortcut}</span>}
    </button>
  );
}
