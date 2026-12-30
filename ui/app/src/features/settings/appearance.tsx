import { Slider } from "@goodfiles/kit";
import { useText } from "../../core/environment";
import { setSetting, useSetting } from "../../core/settings";
import css from "./appearance.module.css";
import { choices, elsewhere } from "./entries";
import { SegmentedSetting, SelectSetting, SettingRow, SettingsPage, useChoices } from "./rows";
import { ThemePicker } from "./theme-picker";

export default function Appearance() {
  return (
    <div className={css.page}>
      <ThemePicker />
      <SettingsPage row={61} gap={0}>
        <Language />
        <Shared name="settings.appearance.density" />
        <TextSize />
        <Shared name="settings.appearance.folderIcons" />
        <ReduceMotion />
      </SettingsPage>
    </div>
  );
}

function Language() {
  const name = "settings.appearance.language";
  const options = useChoices(name, choices[name]);
  return <SelectSetting name={name} setting="settings.language" options={options} />;
}

function ReduceMotion() {
  const name = "settings.appearance.reduceMotion";
  const options = useChoices(name, ["system", "on", "off"]);
  return <SelectSetting name={name} setting="settings.reduceMotion" options={options} />;
}

type SharedName = Exclude<keyof typeof elsewhere, "settings.appearance.textSize">;

/** A setting that another feature declares. It is not shown while that feature is missing. */
function Shared({ name }: { name: SharedName }) {
  const setting = elsewhere[name];
  const options = useChoices<string>(name, choices[name]);
  if (useSetting(setting) === undefined) return null;
  return <SegmentedSetting name={name} setting={setting} options={options} />;
}

const SMALLEST = -1;

function TextSize() {
  const { t } = useText();
  const name = "settings.appearance.textSize";
  const size = useSetting<number | undefined>(elsewhere[name]);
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
          onChange={(step) => void setSetting(elsewhere[name], step + SMALLEST)}
        />
        <span>{t(`${name}.large`)}</span>
      </div>
    </SettingRow>
  );
}
