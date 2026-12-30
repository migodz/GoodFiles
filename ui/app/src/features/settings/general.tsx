import { useEffect } from "react";
import { setSetting, useSetting } from "../../core/settings";
import css from "./appearance.module.css";
import { GlobalShortcut } from "./global-shortcut";
import { readIntegration, setIntegration, useIntegration } from "./integration";
import { SettingsGroup, SettingsPage, SwitchRow } from "./rows";
import { StoredSelect, StoredSwitch } from "./stored-settings";

const BACKGROUND = "settings.runInBackground";

export default function General() {
  useEffect(() => void readIntegration(), []);
  return (
    <div className={css.page}>
      <SettingsPage row={55} gap={22}>
        <SettingsGroup title="settings.general.sectionStartup">
          <DefaultManager />
          <StoredSelect name="settings.general.startup" />
          <Background />
          <GlobalShortcut name="settings.general.globalShortcut" />
        </SettingsGroup>
        <SettingsGroup title="settings.general.sectionTabs">
          <StoredSelect name="settings.general.openFrom" />
          <StoredSelect name="settings.general.lastTab" />
        </SettingsGroup>
        <SettingsGroup title="settings.general.sectionOperations">
          <StoredSwitch name="settings.general.confirmRecycle" />
          <StoredSwitch name="settings.general.verifyCopy" />
          <StoredSwitch name="settings.general.notifyDone" />
        </SettingsGroup>
      </SettingsPage>
    </div>
  );
}

function DefaultManager() {
  const { integration, changing, unavailable } = useIntegration();
  return (
    <SwitchRow
      name="settings.general.defaultManager"
      checked={integration?.defaultFileManager ?? false}
      onChange={(on) => void setIntegration("defaultFileManager", on)}
      busy={changing === "defaultFileManager"}
      unavailable={unavailable}
    />
  );
}

/** Two things that only make sense together: starting with Windows, and staying afterwards. */
function Background() {
  const { integration, changing, unavailable } = useIntegration();
  const stays = useSetting<boolean>(BACKGROUND);
  const change = async (on: boolean) => {
    if (await setIntegration("startWithWindows", on)) await setSetting(BACKGROUND, on);
  };
  return (
    <SwitchRow
      name="settings.general.background"
      checked={(integration?.startWithWindows ?? false) && stays}
      onChange={(on) => void change(on)}
      busy={changing === "startWithWindows"}
      unavailable={unavailable}
    />
  );
}
