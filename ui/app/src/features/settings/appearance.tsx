import { Slider } from "@goodfiles/kit";
import { useText } from "../../core/environment";
import { setSetting, useSetting } from "../../core/settings";
import css from "./appearance.module.css";
import { storedAs } from "./entries";
import { SelectSetting, SettingRow, SettingsPage, useChoices } from "./rows";
import { StoredSegments, StoredSelect } from "./stored-settings";
import { ThemePicker } from "./theme-picker";

export default function Appearance() {
  return (
    <div className={css.page}>
      <ThemePicker />
      <SettingsPage row={61} gap={0}>
        <StoredSelect name="settings.appearance.language" />
        <StoredSegments name="settings.appearance.density" />
        <TextSize />
        <StoredSegments name="settings.appearance.folderIcons" />
        <ReduceMotion />
      </SettingsPage>
    </div>
  );
}

function ReduceMotion() {
  const name = "settings.appearance.reduceMotion";
  const options = useChoices(name, ["system", "on", "off"]);
  return <SelectSetting name={name} setting={storedAs[name]} options={options} />;
}

const SMALLEST = -1;

function TextSize() {
  const { t } = useText();
  const name = "settings.appearance.textSize";
  const size = useSetting<number | undefined>(storedAs[name]);
  if (size === undefined) return null;
  return (
    <SettingRow name={name}>
      <div className={css.size}>
        <span className={css.small}>{t(`${name}.small`)}</span>
        {/* Counted from the left end, so that the bar is filled from there. */}
        <Slider
          label={t(`${name}.title`)}
          value={size - SMALLEST}
          min={0}
          max={4}
          initial={-SMALLEST}
          valueText={t(`${name}.value`, { size: 14 + size })}
          onChange={(step) => void setSetting(storedAs[name], step + SMALLEST)}
        />
        <span>{t(`${name}.large`)}</span>
      </div>
    </SettingRow>
  );
}
