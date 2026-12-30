// What the pages of the settings are made of. Other features use it for their own pages, so
// that all of them look and behave the same.
import { type Option, Segmented, Select, Switch } from "@goodfiles/kit";
import type { ReactNode } from "react";
import { useText } from "../../core/environment";
import { setSetting, useSetting } from "../../core/settings";
import css from "./rows.module.css";

interface PageProps {
  /** Height of a row with its line, from docs/design/screens/settings.md. */
  row: number;
  /** Space above the title of every group but the first. */
  gap: number;
  children: ReactNode;
}

export function SettingsPage({ row, gap, children }: PageProps) {
  return (
    <div className={css.page} style={{ "--row": `${row}px`, "--group-gap": `${gap}px` }}>
      {children}
    </div>
  );
}

interface GroupProps {
  /** Message with the title. It is also the `id` that a search result leads to. */
  title: string;
  /** Message with the explanation of the whole group. */
  description?: string;
  children: ReactNode;
}

export function SettingsGroup({ title, description, children }: GroupProps) {
  const { t } = useText();
  return (
    <section className={css.group} aria-labelledby={title}>
      <h3 id={title} className={css.heading}>
        {t(title)}
      </h3>
      {description && <p className={css.description}>{t(description)}</p>}
      <div className={css.rows}>{children}</div>
    </section>
  );
}

interface RowProps {
  /**
   * Names the messages `<name>.title` and, where there is one, `<name>.description`. It is
   * also the `id` that a search result leads to, see `settingsEntries`.
   */
  name: string;
  /** For the messages, for example how much space something takes. */
  values?: Record<string, string | number>;
  /** Takes the place of the explanation, for example to show a problem. */
  note?: ReactNode;
  /** `id` of the control that a press on the text changes. */
  control?: string;
  /** Its control is not available. */
  disabled?: boolean;
  children: ReactNode;
}

/** One setting: what it is on the left, and what changes it on the right. */
export function SettingRow({ name, values, note, control, disabled, children }: RowProps) {
  const { t, has } = useText();
  const description = note ?? (has(`${name}.description`) && t(`${name}.description`, values));
  const title = t(`${name}.title`, values);
  return (
    <div id={name} className={css.row} data-disabled={disabled || undefined}>
      <div className={css.text}>
        {control ? (
          <label className={css.title} htmlFor={control}>
            {title}
          </label>
        ) : (
          <span className={css.title}>{title}</span>
        )}
        {description && (
          // A press on it is one on the switch. The name of the switch stays the title alone.
          // biome-ignore lint/a11y/useKeyWithClickEvents: the switch has the keys
          // biome-ignore lint/a11y/noStaticElementInteractions: only repeats the label
          <span
            id={`${name}.note`}
            className={css.description}
            onClick={control ? () => document.getElementById(control)?.click() : undefined}
          >
            {description}
          </span>
        )}
      </div>
      {children}
    </div>
  );
}

/** Connects a control with the explanation of its row, for screen readers. */
export function useNote(name: string): { describedBy?: string } {
  const { has } = useText();
  return has(`${name}.description`) ? { describedBy: `${name}.note` } : {};
}

interface SwitchRowProps {
  name: string;
  checked: boolean;
  onChange: (checked: boolean) => void;
  /** Message that says why it is not available. */
  unavailable?: string | false;
  busy?: boolean;
}

export function SwitchRow({ name, checked, onChange, unavailable, busy = false }: SwitchRowProps) {
  const { t } = useText();
  const control = `${name}.switch`;
  return (
    <SettingRow name={name} control={control} disabled={Boolean(unavailable)}>
      <Switch
        id={control}
        checked={checked}
        onChange={onChange}
        {...useNote(name)}
        disabled={Boolean(unavailable)}
        reason={unavailable ? t(unavailable) : undefined}
        busy={busy}
      />
    </SettingRow>
  );
}

interface SettingProps {
  name: string;
  /** Key of the stored value, for example `settings.verifyCopies`. */
  setting: string;
  /** Message that says why it is not available. */
  unavailable?: string | false;
}

/** A switch for a stored setting. */
export function SwitchSetting({ setting, ...row }: SettingProps) {
  const checked = useSetting<boolean>(setting);
  return <SwitchRow {...row} checked={checked} onChange={(on) => void setSetting(setting, on)} />;
}

/** Options with the messages `<name>.<value>`. */
export function useChoices<T extends string>(name: string, values: readonly T[]): Option<T>[] {
  const { t } = useText();
  return values.map((value) => ({ value, label: t(`${name}.${value}`) }));
}

interface ChoiceProps<T extends string> extends SettingProps {
  options: readonly Option<T>[];
}

/** A list to choose from, for a stored setting. */
export function SelectSetting<T extends string>(props: ChoiceProps<T>) {
  const { name, setting, options, unavailable } = props;
  const { t } = useText();
  return (
    <SettingRow name={name} disabled={Boolean(unavailable)}>
      <div className={css.select}>
        <Select
          label={t(`${name}.title`)}
          options={options}
          value={useSetting<T>(setting)}
          onChange={(value) => void setSetting(setting, value)}
          disabled={Boolean(unavailable)}
          reason={unavailable ? t(unavailable) : undefined}
          {...useNote(name)}
        />
      </div>
    </SettingRow>
  );
}

/** Two to four choices side by side, for a stored setting. */
export function SegmentedSetting<T extends string>(props: ChoiceProps<T>) {
  const { name, setting, options, unavailable } = props;
  const { t } = useText();
  return (
    <SettingRow name={name} disabled={Boolean(unavailable)}>
      <Segmented
        label={t(`${name}.title`)}
        options={
          unavailable
            ? options.map((option) => ({ ...option, disabled: true, reason: t(unavailable) }))
            : options
        }
        value={useSetting<T>(setting)}
        onChange={(value) => void setSetting(setting, value)}
        {...useNote(name)}
      />
    </SettingRow>
  );
}
