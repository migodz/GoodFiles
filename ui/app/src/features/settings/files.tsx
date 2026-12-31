import { ChartBarHorizontal, Columns, List, SquaresFour } from "@phosphor-icons/react";
import { useEffect, useState } from "react";
import { useText } from "../../core/environment";
import { useSetting } from "../../core/settings";
import { choices, storedAs } from "./entries";
import css from "./files.module.css";
import { PictureChoice } from "./picture-choice";
import { SegmentedSetting, SettingsGroup, SettingsPage } from "./rows";
import { StoredList, StoredSegments, StoredSwitch } from "./stored-settings";
import { ViewPicture } from "./view-picture";

export default function Files() {
  return (
    <div className={css.page}>
      <DefaultView />
      <SettingsPage row={49} gap={14}>
        <SettingsGroup>
          <StoredSwitch name="settings.files.viewByContent" />
          <StoredSwitch name="settings.files.rememberView" />
        </SettingsGroup>
        <SettingsGroup title="settings.files.sectionSort">
          <StoredSwitch name="settings.files.foldersFirst" />
          <StoredSegments name="settings.files.chineseSort" />
        </SettingsGroup>
        <SettingsGroup title="settings.files.sectionDisplay">
          <StoredList name="settings.files.listColumns" />
          <StoredSwitch name="settings.files.extensions" />
          <StoredSwitch name="settings.files.hiddenItems" command="folder.toggleHidden" />
          <ProtectedItems />
          <DateFormat />
        </SettingsGroup>
        <SettingsGroup title="settings.files.sectionSelection">
          <StoredSwitch name="settings.files.checkboxes" />
          <StoredSwitch name="settings.files.singleClick" />
        </SettingsGroup>
      </SettingsPage>
    </div>
  );
}

function ProtectedItems() {
  const hidden = useSetting<boolean | undefined>(storedAs["settings.files.hiddenItems"]);
  return (
    <StoredSwitch
      name="settings.files.protectedItems"
      unavailable={!hidden && "settings.unavailable.systemFiles"}
    />
  );
}

const VIEW = "settings.files.defaultView";
const icons = {
  list: List,
  gallery: SquaresFour,
  columns: Columns,
  timeline: ChartBarHorizontal,
};

function DefaultView() {
  const { t } = useText();
  if (useSetting(storedAs[VIEW]) === undefined) return null;
  return (
    <PictureChoice
      name={VIEW}
      title={t(`${VIEW}.title`)}
      setting={storedAs[VIEW]}
      choices={choices[VIEW].map((view) => ({
        value: view,
        label: t(`${VIEW}.${view}`),
        icon: icons[view],
        picture: <ViewPicture view={view} />,
      }))}
      height={92}
      gap={14}
    />
  );
}

/** A new one after midnight. */
function useToday(): Date {
  const [today, setToday] = useState(() => new Date());
  useEffect(() => {
    const next = new Date(today.getFullYear(), today.getMonth(), today.getDate() + 1);
    const timer = setTimeout(() => setToday(new Date()), Math.max(+next - Date.now(), 0) + 1000);
    return () => clearTimeout(timer);
  }, [today]);
  return today;
}

/** Both show the same time, so that the difference is plain. */
function DateFormat() {
  const { t, locale } = useText();
  const name = "settings.files.dateFormat";
  const now = useToday();
  const example = new Date(now.getFullYear(), now.getMonth(), now.getDate() - 1, 11, 8);
  const time = { hour: locale === "en" ? "numeric" : "2-digit", minute: "2-digit" } as const;
  const day = { year: "numeric", month: "2-digit", day: "2-digit" } as const;
  const format = (parts: Intl.DateTimeFormatOptions) =>
    new Intl.DateTimeFormat(locale, { ...parts, hour12: locale === "en" }).format(example);
  return (
    <SegmentedSetting
      name={name}
      setting={storedAs[name]}
      options={[
        { value: "relative", label: t(`${name}.relative`, { time: format(time) }) },
        { value: "absolute", label: format({ ...day, ...time }) },
      ]}
    />
  );
}
