import type { IndexedLocation } from "@goodfiles/contracts";
import {
  Button,
  ConfirmDialog,
  FileGlyph,
  Menu,
  Spinner,
  Switch,
  showTip,
  tip,
} from "@goodfiles/kit";
import {
  CheckCircle,
  CloudSlash,
  HardDrive,
  HardDrives,
  Info,
  Pause,
  WarningCircle,
} from "@phosphor-icons/react";
import {
  type FocusEvent,
  type MouseEvent,
  type ReactNode,
  useEffect,
  useId,
  useRef,
  useState,
} from "react";
import { useText } from "../../core/environment";
import { locationAt, useLocations } from "../../core/locations";
import { useSetting } from "../../core/settings";
import { agoText } from "./dates";
import { INDEX_CARD, storedAs } from "./entries";
import {
  addLocation,
  canRebuild,
  countedIn,
  type IndexView,
  pauseIndexing,
  readIndexStatus,
  rebuildIndex,
  removeLocation,
  switchLocation,
  useIndexStatus,
} from "./index-status";
import { isRoot, isSame, isWithin, nameOf } from "./paths";
import { focusFolder, focusNext, PickFolder } from "./pick-folder";
import { SettingsGroup, SettingsPage } from "./rows";
import css from "./search-index.module.css";
import { StatusCard } from "./status-card";
import { StoredList, StoredSwitch } from "./stored-settings";

// Already while the page is being read, so that it seldom appears without its numbers.
void readIndexStatus();

export default function SearchIndex() {
  useEffect(() => void readIndexStatus(), []);
  return (
    <div className={css.page}>
      <SettingsPage row={55} gap={20}>
        <Status />
        <Locations />
        <PinyinSearch />
      </SettingsPage>
    </div>
  );
}

const icons: Record<IndexView["kind"], ReactNode> = {
  upToDate: <CheckCircle size={24} weight="fill" />,
  building: <Spinner size={24} />,
  rebuilding: <Spinner size={24} />,
  updating: <Spinner size={24} />,
  paused: <Pause size={16} weight="fill" />,
  failed: <WarningCircle size={20} />,
  offline: <CloudSlash size={18} />,
  none: <Info size={18} />,
};

function Status() {
  const { t } = useText();
  const { status, view, asking, unavailable } = useIndexStatus();
  const [confirming, setConfirming] = useState(false);
  if (unavailable) {
    return (
      <StatusCard
        id={INDEX_CARD}
        icon={icons.failed}
        tone="danger"
        title={t("settings.index.status.unknown")}
        summary={t(unavailable)}
      >
        <Button onClick={() => void readIndexStatus()}>{t("settings.retry")}</Button>
      </StatusCard>
    );
  }
  const kind = view?.kind;
  const counts = kind === "building" || kind === "rebuilding";
  const plain = kind && t(`settings.index.status.${kind}${counts ? "Unknown" : ""}`);
  const percent = view?.percent ?? null;
  const title =
    percent === null ? plain : t(`settings.index.status.${kind}`, { percent: percent / 100 });
  const button = (): { label: string; press: () => void; reason?: string } => {
    if (kind === "paused") return { label: "resume", press: () => void pauseIndexing(false) };
    if (counts || kind === "updating") {
      return { label: "pause", press: () => void pauseIndexing(true) };
    }
    const press = () => setConfirming(true);
    if (status && !canRebuild(status)) {
      return { label: "rebuild", press, reason: t("settings.unavailable.noIndexLocation") };
    }
    return { label: "rebuild", press };
  };
  const { label, press, reason } = button();
  return (
    <StatusCard
      id={INDEX_CARD}
      icon={kind && icons[kind]}
      tone={kind === "upToDate" ? "success" : kind === "failed" ? "danger" : undefined}
      title={title}
      summary={kind && <Summary none={kind === "none"} />}
      spoken={plain}
    >
      <Button
        busy={asking || !status}
        disabled={reason !== undefined}
        reason={reason}
        onClick={press}
      >
        {t(`settings.index.${label}`)}
      </Button>
      <ConfirmDialog
        open={confirming}
        width={500}
        title={t("settings.index.rebuildTitle")}
        description={t("settings.index.rebuildDescription")}
        confirm={t("settings.index.rebuild")}
        cancel={t("settings.cancel")}
        onClose={() => setConfirming(false)}
        onConfirm={() => {
          setConfirming(false);
          void rebuildIndex();
        }}
      />
    </StatusCard>
  );
}

/** "2 minutes ago" becomes three while it is on screen. */
const AGAIN_MS = 20_000;

function Summary({ none }: { none: boolean }) {
  const text = useText();
  const { t, bytes } = text;
  const status = useIndexStatus((state) => state.status);
  const [, setTicks] = useState(0);
  useEffect(() => {
    const timer = setInterval(() => setTicks((ticks) => ticks + 1), AGAIN_MS);
    return () => clearInterval(timer);
  }, []);
  if (none) return t("settings.index.status.noneDescription");
  if (!status) return null;
  const counted = countedIn(status);
  const count = counted.reduce((sum, { items }) => sum + items, 0);
  const size = bytes(status.diskBytes);
  const updated = Math.max(...counted.map(({ updatedMs }) => updatedMs ?? 0));
  if (updated <= 0) return t("settings.index.summaryNew", { count, size });
  return t("settings.index.summary", { count, time: agoText(new Date(updated), text), size });
}

function Locations() {
  const { t } = useText();
  const { status, unavailable } = useIndexStatus();
  const list = useRef<HTMLDivElement>(null);
  const add = (path: string) => {
    const known = useIndexStatus.getState().status?.locations ?? [];
    // One that is switched off does not index what is in it.
    const same = known.find((each) => isSame(each.path, path));
    const around = known.find((each) => each.enabled && isWithin(path, each.path));
    const found = same ?? around;
    if (!found) return void addLocation(path);
    focusFolder(list.current, found.path);
    if (!found.enabled && found.partOf === null) void switchLocation(found.path, true);
  };
  const remove = (path: string) => {
    focusNext(list.current, path);
    void removeLocation(path);
  };
  return (
    <SettingsGroup title="settings.index.sectionLocations">
      <div ref={list}>
        {status?.locations.map((location) => (
          <Location key={location.path} location={location} onRemove={remove} />
        ))}
        <PickFolder
          label={t("settings.index.addLocation")}
          reason={unavailable ? t(unavailable) : undefined}
          className={css.add}
          onPick={add}
        />
      </div>
    </SettingsGroup>
  );
}

/** Drives have names of their own. */
function useNameOf(): (path: string) => string {
  const items = useLocations((state) => state.items);
  return (path) => locationAt(path, items)?.label ?? nameOf(path);
}

interface LocationProps {
  location: IndexedLocation;
  onRemove: (path: string) => void;
}

function Location({ location, onRemove }: LocationProps) {
  const { t } = useText();
  const { path, enabled, state, items, checkMinutes, partOf } = location;
  const label = useNameOf();
  const busy = useIndexStatus(({ edits }) => edits.some((edit) => edit.path === path));
  const [point, setPoint] = useState<{ x: number; y: number } | null>(null);
  const id = useId();
  const own = !isRoot(path);
  const offline = state === "offline";
  const Drive = path.startsWith("\\\\") ? HardDrives : HardDrive;
  const update = () => {
    if (offline) return t("settings.index.notConnected");
    if (partOf !== null) return t("settings.index.partOf", { location: label(partOf) });
    if (enabled && state === "failed") return t("settings.index.notUpdated");
    if (checkMinutes === null) return t("settings.index.realtime");
    return t("settings.index.interval", { count: checkMinutes });
  };
  const onContextMenu = (event: MouseEvent) => {
    if (!own) return;
    event.preventDefault();
    const box = event.currentTarget.getBoundingClientRect();
    // The menu key says nothing about the mouse.
    const byKey = event.clientX === 0 && event.clientY === 0;
    setPoint(byKey ? { x: box.left, y: box.bottom } : { x: event.clientX, y: event.clientY });
  };
  // Two folders can have the same name, and only their paths tell which is which.
  const onFocus = ({ target, currentTarget }: FocusEvent) => {
    if (own && partOf === null && target.matches(":focus-visible")) {
      showTip(currentTarget.querySelector("label"));
    }
  };
  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: the menu key reaches it from the switch
    <div
      className={css.location}
      data-folder={path}
      data-disabled={partOf !== null || undefined}
      onContextMenu={onContextMenu}
      onFocus={onFocus}
    >
      <span className={css.icon} aria-hidden="true">
        {offline ? (
          <CloudSlash size={20} />
        ) : own ? (
          <FileGlyph kind="folder" size={20} />
        ) : (
          <Drive size={20} />
        )}
      </span>
      <span className={css.text}>
        <label className={css.name} htmlFor={id} {...tip(path, { cut: !own })}>
          {label(path)}
        </label>
        <span id={`${id}-update`} className={css.update}>
          {update()}
        </span>
        <span id={`${id}-path`} hidden>
          {path}
        </span>
      </span>
      {enabled && partOf === null && (
        <span className={css.count}>{t("settings.items", { count: items })}</span>
      )}
      <Switch
        id={id}
        checked={enabled || partOf !== null}
        onChange={(on) => void switchLocation(path, on)}
        describedBy={own ? `${id}-path ${id}-update` : `${id}-update`}
        disabled={partOf !== null}
        reason={
          partOf === null
            ? undefined
            : t("settings.unavailable.indexedWithin", { location: label(partOf) })
        }
        busy={busy}
      />
      {point && (
        <Menu
          label={label(path)}
          entries={[
            {
              id: "remove",
              label: t("settings.index.remove"),
              onSelect: () => onRemove(path),
            },
          ]}
          anchor={point}
          onClose={() => setPoint(null)}
        />
      )}
    </div>
  );
}

function PinyinSearch() {
  const pinyin = useSetting<boolean>(storedAs["settings.index.pinyin"]);
  const unavailable = !pinyin && "settings.unavailable.pinyin";
  return (
    <SettingsGroup title="settings.index.sectionPinyin">
      <StoredSwitch name="settings.index.pinyin" />
      <StoredSwitch name="settings.index.polyphones" unavailable={unavailable} />
      <StoredList name="settings.index.fuzzySounds" unavailable={unavailable} />
      <StoredSwitch name="settings.index.contents" height={59} />
    </SettingsGroup>
  );
}
