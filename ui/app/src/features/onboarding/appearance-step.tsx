import { Select } from "@goodfiles/kit";
import { useText } from "../../core/environment";
import { useSetting } from "../../core/settings";
import { choices } from "../settings/entries";
import { useChoices } from "../settings/rows";
import { Picture } from "../settings/theme-picker";
import css from "./appearance-step.module.css";
import { choose } from "./store";

const themes = [
  { value: "light", label: "onboarding.themeLight" },
  { value: "dark", label: "onboarding.themeDark" },
  { value: "system", label: "onboarding.themeSystem" },
] as const;

export function AppearanceStep() {
  const { t } = useText();
  const chosen = useSetting<string>("settings.theme");
  const language = useSetting<string>("settings.language");
  const languages = useChoices<string>(
    "settings.appearance.language",
    choices["settings.appearance.language"],
  );
  return (
    <>
      <div role="radiogroup" aria-labelledby="onboarding-title" className={css.themes}>
        {themes.map(({ value, label }) => (
          <label key={value} className={css.theme}>
            <input
              type="radio"
              name="onboarding-theme"
              className={css.input}
              checked={value === chosen}
              onChange={() => choose("settings.theme", value)}
            />
            <span className={css.picture} aria-hidden="true">
              {value === "system" ? (
                <>
                  <Picture theme="light" half />
                  <Picture theme="dark" half />
                </>
              ) : (
                <Picture theme={value} />
              )}
            </span>
            <span className={css.name}>{t(label)}</span>
          </label>
        ))}
      </div>
      <div className={css.language}>
        <span className={css.label}>{t("onboarding.language")}</span>
        <Select
          label={t("onboarding.language")}
          options={languages}
          value={language}
          onChange={(value) => choose("settings.language", value)}
        />
      </div>
    </>
  );
}
