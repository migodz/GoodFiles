import { LockSimple, Prohibit } from "@phosphor-icons/react";
import { useEffect } from "react";
import { useText } from "../../core/environment";
import { useSetting } from "../../core/settings";
import {
  SegmentedSetting,
  SettingRow,
  SettingsGroup,
  SettingsPage,
  SwitchSetting,
  useChoices,
} from "../settings/rows";
import { permissions, reads } from "./entries";
import { Models } from "./models";
import css from "./settings-page.module.css";
import { readAiStatus, useAi } from "./status";

// Already while the page is being read, so that it seldom appears without its texts.
void readAiStatus();

export default function AiSettings() {
  useEffect(() => void readAiStatus(), []);
  return (
    <SettingsPage row={57} gap={22}>
      <SettingsGroup closed>
        <SwitchSetting name="ai.enable" setting="ai.enabled" height={61} />
      </SettingsGroup>
      <Models />
      <Reading />
      <Changes />
    </SettingsPage>
  );
}

function Reading() {
  const enabled = useSetting<boolean>("ai.enabled");
  const model = useSetting<string>("ai.model");
  const missing = useAi(({ status }) => status?.local.state === "notInstalled");
  const options = useChoices("ai.permission", permissions);
  const unavailable = !enabled
    ? "ai.unavailable.off"
    : model === "local" && missing && "ai.unavailable.modelMissing";
  return (
    <SettingsGroup title="ai.sectionRead" closed>
      {reads.map((name) => (
        <SegmentedSetting
          key={name}
          name={name}
          setting={name}
          options={options}
          unavailable={unavailable}
        />
      ))}
    </SettingsGroup>
  );
}

/** Nothing can be chosen here. It says what AI never does by itself. */
function Changes() {
  const { t } = useText();
  return (
    <SettingsGroup title="ai.sectionChange">
      <SettingRow name="ai.changeFiles" height={59}>
        <span className={css.fixed}>
          <LockSimple size={15} aria-hidden />
          {t("ai.changeFiles.value")}
        </span>
      </SettingRow>
      <SettingRow name="ai.deleteFiles">
        <span className={css.fixed}>
          <Prohibit size={15} aria-hidden />
          {t("ai.deleteFiles.value")}
        </span>
      </SettingRow>
    </SettingsGroup>
  );
}
