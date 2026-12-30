import { locales } from "@goodfiles/i18n";
import { Slider } from "@goodfiles/kit";
import { useText } from "../../core/environment";
import { setSetting, useSetting } from "../../core/settings";
import css from "./appearance.module.css";
import { elsewhere } from "./entries";
import { SegmentedSetting, SelectSetting, SettingRow, SettingsPage } from "./rows";
import { ThemePicker } from "./theme-picker";

export default function Appearance() {
  const { t } = useText();
  const choices = <T extends string>(name: string, values: readonly T[]) =>
    values.map((value) => ({ value, label: t(`${name}.${value}`) }));
  const language = "settings.appearance.language";
  const reduceMotion = "settings.appearance.reduceMotion";
  return (
    <div className={css.page}>
      <ThemePicker />
      <SettingsPage row={61} gap={0}>
        <SelectSetting
          name={language}
          setting="settings.language"
          options={choices(language, ["system", ...locales])}
        />
        <Shared
          name="settings.appearance.density"
          values={["comfortable", "standard", "compact"]}
        />
        <TextSize />
        <Shared name="settings.appearance.folderIcons" values={["contents", "plain"]} />
        <SelectSetting
          name={reduceMotion}
          setting="settings.reduceMotion"
          options={choices(reduceMotion, ["system", "on", "off"])}
        />
      </SettingsPage>
    </div>
  );
}

/** A setting that another feature declares. It is not shown while that feature is missing. */
function Shared({ name, values }: { name: keyof typeof elsewhere; values: readonly string[] }) {
  const { t } = useText();
  const setting = elsewhere[name];
  if (useSetting(setting) === undefined) return null;
  const options = values.map((value) => ({ value, label: t(`${name}.${value}`) }));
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
