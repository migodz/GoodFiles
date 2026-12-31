// What the pages of the settings are made of. Other features use it for their own pages, so
// that all of them look and behave the same.
import { Chip, Keys, type Option, Segmented, Select, Switch } from "@goodfiles/kit";
import { type KeyboardEvent, type ReactNode, useRef, useState } from "react";
import { useShortcut } from "../../core/commands";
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
  /** Message with the title. Without one the rows stand alone. */
  title?: string;
  /** Where a search result leads to, if that is not `title`. */
  id?: string;
  /** Message with the explanation of the whole group. */
  description?: string;
  /** The last row has a line below it as well. */
  closed?: boolean;
  children: ReactNode;
}

export function SettingsGroup({ title, id = title, description, closed, children }: GroupProps) {
  const { t } = useText();
  const line = { "data-closed": closed || undefined };
  if (!title) {
    return (
      <div className={`${css.group} ${css.bare}`} {...line}>
        {children}
      </div>
    );
  }
  return (
    <section className={css.group} aria-labelledby={`${title}.title`} {...line}>
      <div id={id} className={css.head}>
        <h3 id={`${title}.title`} className={css.heading}>
          {t(title)}
        </h3>
        {description && <p className={css.description}>{t(description)}</p>}
      </div>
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
  /** Smaller text after the title, such as how much space something takes. */
  beside?: ReactNode;
  /** Takes the place of the explanation, for example to show a problem. */
  note?: ReactNode;
  /** The note says that something is wrong. */
  tone?: "warning" | "danger" | undefined;
  /** `id` of the control that a press on the text changes. */
  control?: string;
  /** Its control is not available. */
  disabled?: boolean;
  /** Where the design gives one row more room than the others, with its line. */
  height?: number;
  children: ReactNode;
}

/** One setting: what it is on the left, and what changes it on the right. */
export function SettingRow(props: RowProps) {
  const { name, values, beside, note, tone, control, disabled, height, children } = props;
  const { t, has } = useText();
  const description = note ?? (has(`${name}.description`) && t(`${name}.description`, values));
  const title = t(`${name}.title`, values);
  return (
    <div
      id={name}
      className={css.row}
      style={height === undefined ? undefined : { "--row": `${height}px` }}
      data-disabled={disabled || undefined}
    >
      <div className={css.text}>
        {control ? (
          <label className={css.title} htmlFor={control}>
            {title}
          </label>
        ) : (
          <span className={css.title}>
            {title}
            {beside && <span className={css.beside}>{beside}</span>}
          </span>
        )}
        {description && (
          // A press on it is one on the switch. The name of the switch stays the title alone.
          // biome-ignore lint/a11y/useKeyWithClickEvents: the switch has the keys
          // biome-ignore lint/a11y/noStaticElementInteractions: only repeats the label
          <span
            id={`${name}.note`}
            className={css.description}
            data-tone={tone}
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

/**
 * Connects a control with the explanation of its row, for screen readers. While it is not
 * available, they say why instead.
 */
export function useNote(name: string, unavailable?: string | false): { describedBy?: string } {
  const { has } = useText();
  return !unavailable && has(`${name}.description`) ? { describedBy: `${name}.note` } : {};
}

interface SwitchRowProps {
  name: string;
  checked: boolean;
  onChange: (checked: boolean) => void;
  /** Message that says why it is not available. */
  unavailable?: string | false;
  busy?: boolean;
  /** Command that changes the same, for its shortcut. */
  command?: string;
  height?: number;
}

export function SwitchRow(props: SwitchRowProps) {
  const { name, checked, onChange, unavailable, busy = false, command, height } = props;
  const { t } = useText();
  const control = `${name}.switch`;
  const shortcut = useShortcut(command);
  return (
    <SettingRow
      name={name}
      control={control}
      disabled={Boolean(unavailable)}
      {...(height !== undefined && { height })}
    >
      {shortcut && (
        <span className={css.keys}>
          <Keys shortcut={shortcut} />
        </span>
      )}
      <Switch
        id={control}
        checked={checked}
        onChange={onChange}
        {...useNote(name, unavailable)}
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

/** A switch for a stored setting. Like all of them, it is not there while the setting is not. */
export function SwitchSetting({
  setting,
  ...row
}: SettingProps & { command?: string; height?: number }) {
  const checked = useSetting<boolean | undefined>(setting);
  if (checked === undefined) return null;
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

interface SelectProps<T extends string> extends ChoiceProps<T> {
  /** Stores numbers. */
  numeric?: boolean;
  /** A button that belongs to the setting, on the left of the list. */
  before?: ReactNode;
}

/** A list to choose from, for a stored setting. */
export function SelectSetting<T extends string>(props: SelectProps<T>) {
  const { name, setting, options, unavailable, numeric, before } = props;
  const { t } = useText();
  const value = useSetting<T | number | undefined>(setting);
  const note = useNote(name, unavailable);
  if (value === undefined) return null;
  return (
    <SettingRow name={name} disabled={Boolean(unavailable)}>
      {before && <div className={css.before}>{before}</div>}
      <div className={css.select}>
        <Select
          label={t(`${name}.title`)}
          options={options}
          value={String(value) as T}
          onChange={(next) => void setSetting(setting, numeric ? Number(next) : next)}
          disabled={Boolean(unavailable)}
          reason={unavailable ? t(unavailable) : undefined}
          {...note}
        />
      </div>
    </SettingRow>
  );
}

/** Two to four choices side by side, for a stored setting. */
export function SegmentedSetting<T extends string>(props: ChoiceProps<T>) {
  const { name, setting, options, unavailable } = props;
  const { t } = useText();
  const value = useSetting<T | undefined>(setting);
  const note = useNote(name, unavailable);
  if (value === undefined) return null;
  return (
    <SettingRow name={name} disabled={Boolean(unavailable)}>
      <Segmented
        label={t(`${name}.title`)}
        options={
          unavailable
            ? options.map((option) => ({ ...option, disabled: true, reason: t(unavailable) }))
            : options
        }
        value={value}
        onChange={(next) => void setSetting(setting, next)}
        {...note}
      />
    </SettingRow>
  );
}

/** Any number of choices, for a stored list. One stop for Tab, and the space bar chooses. */
export function MultipleSetting<T extends string>(props: ChoiceProps<T>) {
  const { name, setting, options, unavailable } = props;
  const { t } = useText();
  const value = useSetting<readonly T[] | undefined>(setting);
  const note = useNote(name, unavailable);
  const group = useRef<HTMLDivElement>(null);
  const [stop, setStop] = useState(0);
  if (value === undefined) return null;

  const onKeyDown = (event: KeyboardEvent) => {
    const by = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[event.key];
    if (!by || event.altKey || event.ctrlKey || event.metaKey) return;
    event.preventDefault();
    const next = (stop + by + options.length) % options.length;
    setStop(next);
    (group.current?.children[next] as HTMLElement | undefined)?.focus();
  };
  const toggle = (own: T) => {
    const chosen = options
      .map((option) => option.value)
      .filter((each) => (each === own ? !value.includes(own) : value.includes(each)));
    void setSetting(setting, chosen);
  };
  return (
    <SettingRow name={name} disabled={Boolean(unavailable)}>
      <div
        ref={group}
        role="group"
        aria-label={t(`${name}.title`)}
        className={css.chips}
        onKeyDown={onKeyDown}
      >
        {options.map((option, i) => (
          <Chip
            key={option.value}
            kind="multiple"
            selected={value.includes(option.value)}
            tabIndex={i === stop ? 0 : -1}
            disabled={Boolean(unavailable)}
            reason={unavailable ? t(unavailable) : undefined}
            onFocus={() => setStop(i)}
            onClick={() => toggle(option.value)}
            {...note}
          >
            {option.label}
          </Chip>
        ))}
      </div>
    </SettingRow>
  );
}
