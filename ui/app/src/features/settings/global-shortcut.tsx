import { useEffect } from "react";
import { useText } from "../../core/environment";
import { GLOBAL_USUAL, readGlobalShortcut, useGlobalShortcut } from "../../core/global-shortcut";
import { SettingRow } from "./rows";
import { type Trouble, useShortcutControl } from "./shortcut-control";

/** The shortcut that works in every application, for a row with this id and name. */
export function useGlobalControl(id: string, label: string) {
  const { shortcut, active, unavailable, refused } = useGlobalShortcut();
  useEffect(() => {
    void readGlobalShortcut();
    return () => useGlobalShortcut.setState({ refused: false });
  }, []);
  let trouble: Trouble | null = null;
  if (refused) trouble = { text: "settings.shortcuts.conflictInUse" };
  else if (shortcut && !active) {
    trouble = { text: "settings.shortcuts.conflictGlobal", reassign: true };
  }
  const { note, tone, control } = useShortcutControl({
    id,
    label,
    command: null,
    shortcuts: shortcut === undefined ? undefined : shortcut === null ? [] : [shortcut],
    usual: [GLOBAL_USUAL],
    trouble,
    unavailable,
  });
  return { note, tone, control, disabled: Boolean(unavailable) };
}

/** A row of the settings with it. The host keeps the shortcut. */
export function GlobalShortcut({ name }: { name: string }) {
  const { t } = useText();
  const { control, ...row } = useGlobalControl(name, t(`${name}.title`));
  return (
    <SettingRow name={name} {...row}>
      {control}
    </SettingRow>
  );
}
