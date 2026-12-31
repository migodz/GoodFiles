import { Button } from "@goodfiles/kit";
import { Cloud, ShieldCheck, WarningCircle } from "@phosphor-icons/react";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { useText } from "../../core/environment";
import { showError } from "../../core/notice";
import { useSetting } from "../../core/settings";
import { connectedApps, useAiStatus, useMcpStatus, usesCloud } from "./assistants";
import { ClearHistory } from "./clear-history";
import { PRIVACY_CARD, storedAs } from "./entries";
import { ExcludedFolders } from "./excluded-folders";
import { readIndexStatus } from "./index-status";
import { SelectSetting, SettingsGroup, SettingsPage } from "./rows";
import { StatusCard } from "./status-card";
import { appsSection, openApps, openSubpage, type Subpage } from "./store";
import { StoredSegments, StoredSwitch } from "./stored-settings";

void readIndexStatus();

export default function Privacy() {
  useEffect(() => void readIndexStatus(), []);
  return (
    <SettingsPage row={53} gap={18}>
      <Status />
      <ExcludedFolders />
      <SettingsGroup title="settings.privacy.sectionHistory">
        <StoredSwitch name="settings.privacy.recentFiles" />
        <StoredSwitch name="settings.privacy.searchHistory" />
        <Activity />
        <ClearHistory />
      </SettingsGroup>
      <SettingsGroup title="settings.privacy.sectionPermissions">
        <StoredSegments name="settings.privacy.protected" />
      </SettingsGroup>
    </SettingsPage>
  );
}

function Status() {
  const { t } = useText();
  const [reading, setReading] = useState(false);
  const aiAnswer = useAiStatus();
  const mcpAnswer = useMcpStatus();
  const { now: ai } = aiAnswer;
  const { now: mcp } = mcpAnswer;
  const reason = aiAnswer.reason ?? mcpAnswer.reason;
  const retried = useRef(false);
  useLayoutEffect(() => {
    if (!retried.current || reason !== undefined) return;
    retried.current = false;
    // The button is gone, and the keyboard would be nowhere.
    if (document.activeElement === document.body) document.getElementById(PRIVACY_CARD)?.focus();
  }, [reason]);
  if (reason !== undefined) {
    const again = async () => {
      retried.current = true;
      setReading(true);
      const failed = [aiAnswer, mcpAnswer].filter((each) => each.reason !== undefined);
      await Promise.all(failed.map(({ read }) => read()));
      setReading(false);
    };
    return (
      <StatusCard
        id={PRIVACY_CARD}
        icon={<WarningCircle size={20} />}
        tone="danger"
        title={t("settings.privacy.status.unknown")}
        summary={t(reason)}
        spoken={t("settings.privacy.status.unknown")}
      >
        <Button busy={reading} onClick={() => void again()}>
          {t("settings.retry")}
        </Button>
      </StatusCard>
    );
  }
  // Nothing is claimed before it is known.
  const known = ai !== undefined && mcp !== undefined;
  const cloud = Boolean(ai && usesCloud(ai));
  const apps = mcp ? connectedApps(mcp) : 0;
  const title = t(`settings.privacy.status.${cloud ? "cloudTitle" : "title"}`);
  return (
    <StatusCard
      id={PRIVACY_CARD}
      icon={cloud ? <Cloud size={24} /> : <ShieldCheck size={24} weight="fill" />}
      tone={cloud ? undefined : "success"}
      title={known ? title : undefined}
      summary={
        known &&
        (apps > 0
          ? t("settings.privacy.status.description", { count: apps })
          : t("settings.privacy.status.descriptionNone"))
      }
      spoken={known ? title : undefined}
    >
      {appsSection() && (
        <Button onClick={() => openApps().catch(showError)}>
          {t("settings.privacy.status.manage")}
        </Button>
      )}
    </StatusCard>
  );
}

const activity: Subpage = {
  title: "settings.privacy.activity.title",
  load: () => import("./activity"),
};

/** In days. 0 keeps everything. */
const PERIODS = [7, 30, 90, 365];

function Activity() {
  const { t } = useText();
  const name = "settings.privacy.activity";
  const kept = useSetting<number>(storedAs[name]);
  // Settings that were imported can have another one.
  const days = kept === 0 || PERIODS.includes(kept) ? PERIODS : [...PERIODS, kept];
  // The page is there when it is opened. A failure is told then.
  useEffect(() => void activity.load().catch(() => undefined), []);
  return (
    <SelectSetting
      name={name}
      setting={storedAs[name]}
      numeric
      options={[
        ...days
          .toSorted((a, b) => a - b)
          .map((count) => ({ value: String(count), label: t(`${name}.keepDays`, { count }) })),
        { value: "0", label: t(`${name}.keepForever`) },
      ]}
      before={
        <Button
          describedBy={`${name}.note`}
          onClick={(event) => openSubpage(activity, event.currentTarget).catch(showError)}
        >
          {t(`${name}.view`)}
        </Button>
      }
    />
  );
}
