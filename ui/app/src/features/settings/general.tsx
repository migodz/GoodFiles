import { useEffect } from "react";
import { setSetting, useSetting } from "../../core/settings";
import css from "./appearance.module.css";
import { GlobalShortcut } from "./global-shortcut";
import { readIntegration, setIntegration, useIntegration } from "./integration";
import { SettingsGroup, SettingsPage, SwitchRow } from "./rows";
import { StoredSelect, StoredSwitch } from "./stored-settings";

const BACKGROUND = "settings.runInBackground";

// Already while the page is being read, so that the switches are seldom seen to change.
void readIntegration();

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
  const key = "defaultFileManager";
  return (
    <SwitchRow
      name="settings.general.defaultManager"
      checked={changing[key] ?? integration?.[key] ?? false}
      onChange={(on) => void setIntegration(key, on)}
      busy={key in changing || (!integration && !unavailable)}
      unavailable={unavailable}
    />
  );
}

/** Two things that only make sense together: starting with Windows, and staying afterwards. */
function Background() {
  const { integration, changing, unavailable } = useIntegration();
  const stays = useSetting<boolean>(BACKGROUND);
  const key = "startWithWindows";
  return (
    <SwitchRow
      name="settings.general.background"
      checked={changing[key] ?? ((integration?.[key] ?? false) && stays)}
      onChange={(on) => void setIntegration(key, on, () => setSetting(BACKGROUND, on))}
      busy={key in changing || (!integration && !unavailable)}
      unavailable={unavailable}
    />
  );
}
