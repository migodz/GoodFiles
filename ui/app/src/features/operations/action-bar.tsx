// The bar at the bottom for what is selected, until core provides one for every page.
import { IconButton, Menu, type MenuEntry, Opener } from "@goodfiles/kit";
import { DotsThree } from "@phosphor-icons/react";
import { commandTitle } from "../../core/command-items";
import { findCommand, runCommand, shortcutsOf, useCommandEnabled } from "../../core/commands";
import { useText } from "../../core/environment";
import css from "./action-bar.module.css";
import { KeyGroup } from "./key-group";

interface Props {
  /** For example how many are selected. It is read out when it changes. */
  summary: string;
  /** Commands, the most important one first. */
  actions: readonly string[];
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
          {actions.map((command) => (
            <Action key={command} command={command} />
          ))}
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

function Action({ command: id }: { command: string }) {
  const { t } = useText();
  const enabled = useCommandEnabled(id);
  const command = findCommand(id);
  if (!command) return null;
  const { icon: Glyph } = command;
  const [shortcut] = shortcutsOf(command);
  return (
    <button
      type="button"
      className={css.action}
      aria-disabled={!enabled || undefined}
      onClick={() => runCommand(id)}
    >
      {Glyph && <Glyph size={16} aria-hidden />}
      {commandTitle(id, t)}
      {shortcut && <span className={css.keys}>{shortcut}</span>}
    </button>
  );
}
