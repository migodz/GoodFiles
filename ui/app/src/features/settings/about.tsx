import { Button, ConfirmDialog, ignoreHeldKey, Segmented, Spinner } from "@goodfiles/kit";
import {
  ArrowUpRight,
  BookOpen,
  CaretRight,
  ChatText,
  CheckCircle,
  type Icon,
  Info,
  Notebook,
  Scales,
  WarningCircle,
} from "@phosphor-icons/react";
import {
  type MouseEvent,
  type ReactNode,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { useEnvironment, useText } from "../../core/environment";
import { showError } from "../../core/notice";
import { setSetting, useSetting } from "../../core/settings";
import { Logo } from "../frame/logo";
import css from "./about.module.css";
import { Backup, Restore } from "./backup";
import { momentInline } from "./dates";
import { ABOUT_CARD, choices, storedAs } from "./entries";
import { SettingRow, SettingsGroup, SettingsPage, useChoices, useNote } from "./rows";
import { openSubpage, type Subpage } from "./store";
import { StoredSwitch } from "./stored-settings";
import {
  channelChanged,
  checkForUpdate,
  downloadUpdate,
  readUpdateStatus,
  restart,
  restartWhenDone,
  stopWaiting,
  useUpdate,
} from "./update";
import { openWebPage, webPages } from "./web-pages";

const NAME = "settings.about";

// Already while the page is being read, so that it seldom appears without the state.
void readUpdateStatus();

export default function About() {
  useEffect(() => void readUpdateStatus(), []);
  const version = useEnvironment((state) => state.info?.version ?? "");
  const managed = useUpdate(({ status }) => status?.state === "managed");
  const unavailable = managed && "settings.unavailable.managedUpdates";
  return (
    <div className={css.page}>
      <VersionCard version={version} />
      <SettingsPage row={53} gap={16}>
        <SettingsGroup>
          <StoredSwitch name={`${NAME}.autoUpdate`} unavailable={unavailable} />
          <Channel unavailable={unavailable} />
        </SettingsGroup>
        <SettingsGroup title={`${NAME}.sectionSettings`}>
          <Backup />
          <Restore />
        </SettingsGroup>
        <SettingsGroup title={`${NAME}.sectionSupport`}>
          <Support version={version} />
        </SettingsGroup>
      </SettingsPage>
    </div>
  );
}

interface Look {
  icon: ReactNode;
  tone?: "success" | "danger";
  text: string;
}

const done = <CheckCircle size={16} weight="fill" />;
const failed = <WarningCircle size={14} />;

/** What the line below the version says, or nothing. */
function useLook(): Look | null {
  const text = useText();
  const { t } = text;
  const { status, unavailable, waiting } = useUpdate();
  if (unavailable) return { icon: failed, tone: "danger", text: t("error.unavailable") };
  switch (status?.state) {
    case "checking":
      return { icon: <Spinner />, text: t(`${NAME}.checking`) };
    case "latest": {
      const time = momentInline(new Date(status.checkedMs), text);
      return { icon: done, tone: "success", text: t(`${NAME}.upToDate`, { time }) };
    }
    case "available":
      return { icon: <Info size={16} />, text: t(`${NAME}.available`, status) };
    case "downloading": {
      const percent = status.percent / 100;
      return { icon: <Spinner />, text: t(`${NAME}.downloading`, { percent }) };
    }
    case "ready":
      return {
        icon: done,
        tone: "success",
        text: t(`${NAME}.${waiting ? "waitingForTransfers" : "ready"}`),
      };
    case "checkFailed":
    case "installFailed":
      return { icon: failed, tone: "danger", text: t(`${NAME}.${status.state}`) };
    default:
      return null;
  }
}

interface Action {
  label: string;
  press: () => void;
  /** Why it is not available. */
  reason?: string;
  busy?: boolean;
}

/** What can be done now, or nothing. `ask` gets the number of transfers in the way of a restart. */
function useAction(ask: (transfers: number) => void): Action | null {
  const { status, unavailable, restarting, waiting } = useUpdate();
  const check = { label: `${NAME}.checkUpdates`, press: () => void checkForUpdate() };
  if (unavailable) return { ...check, reason: "error.unavailable" };
  switch (status?.state) {
    case "checking":
      return { ...check, reason: `${NAME}.checking` };
    case "managed":
      return { ...check, reason: "settings.unavailable.managedUpdates" };
    case "checkFailed":
      return { ...check, label: "settings.retry" };
    case "available":
      return { label: `${NAME}.download`, press: () => void downloadUpdate(status.version) };
    case "installFailed":
      return { label: "settings.retry", press: () => void downloadUpdate(status.version) };
    case "downloading":
      return null;
    case "ready":
      if (waiting) return { label: "settings.cancel", press: stopWaiting };
      return {
        label: `${NAME}.restart`,
        press: () => void restart().then((transfers) => transfers > 0 && ask(transfers)),
        busy: restarting,
      };
    default:
      return check;
  }
}

function VersionCard({ version }: { version: string }) {
  const { t } = useText();
  const [asking, setAsking] = useState(false);
  const [transfers, setTransfers] = useState(0);
  const look = useLook();
  const action = useAction((count) => {
    setTransfers(count);
    setAsking(true);
  });
  const state = useUpdate(({ status, waiting }) => `${status?.state} ${waiting}`);
  // Not again with every percent.
  // biome-ignore lint/correctness/useExhaustiveDependencies: the text as it was when that changed
  const spoken = useMemo(() => look?.text, [state, t]);

  const card = useRef<HTMLDivElement>(null);
  const hasKeyboard = useRef(false);
  const hasButton = action !== null;
  useLayoutEffect(() => {
    // The button is gone, and the keyboard would be nowhere.
    if (hasButton || !hasKeyboard.current) return;
    hasKeyboard.current = false;
    card.current?.focus({ preventScroll: true });
  }, [hasButton]);
  return (
    <div
      ref={card}
      id={ABOUT_CARD}
      role="group"
      aria-label={t(`${NAME}.appName`)}
      tabIndex={-1}
      className={css.card}
    >
      <span className={css.logo}>
        <Logo />
      </span>
      <div className={css.text}>
        <p className={css.name}>{t(`${NAME}.appName`)}</p>
        <p className={css.version}>{t(`${NAME}.version`, { version })}</p>
        {look && (
          <p className={css.status}>
            <span className={css.icon} data-tone={look.tone}>
              {look.icon}
            </span>
            {look.text}
          </p>
        )}
      </div>
      <span role="status" className={css.spoken}>
        {spoken}
      </span>
      {action && (
        <span className={css.action}>
          <Button
            busy={action.busy ?? false}
            disabled={action.reason !== undefined}
            reason={action.reason && t(action.reason)}
            onClick={action.press}
            onFocus={() => {
              hasKeyboard.current = true;
            }}
            onBlur={() => {
              hasKeyboard.current = false;
            }}
          >
            {t(action.label)}
          </Button>
        </span>
      )}
      <ConfirmDialog
        open={asking}
        width={500}
        title={t(`${NAME}.restartTitle`)}
        description={t(`${NAME}.restartDescription`, { count: transfers })}
        confirm={t(`${NAME}.restartConfirm`)}
        cancel={t("settings.cancel")}
        onClose={() => setAsking(false)}
        onConfirm={() => {
          setAsking(false);
          void restartWhenDone();
        }}
      />
    </div>
  );
}

function Channel({ unavailable }: { unavailable: string | false }) {
  const { t } = useText();
  const name = `${NAME}.channel` as const;
  const value = useSetting<string>(storedAs[name]);
  const options = useChoices<string>(name, choices[name]);
  const note = useNote(name, unavailable);
  const change = async (next: string) => {
    if (await setSetting(storedAs[name], next)) await channelChanged();
  };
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
        onChange={(next) => void change(next)}
        {...note}
      />
    </SettingRow>
  );
}

const licenses: Subpage = { title: `${NAME}.licenses`, load: () => import("./licenses") };

function Support({ version }: { version: string }) {
  const { t } = useText();
  // The page is there when it is opened. A failure is told then.
  useEffect(() => void licenses.load().catch(() => undefined), []);
  return (
    <>
      <SupportRow
        id={`${NAME}.releaseNotes`}
        icon={Notebook}
        title={t(`${NAME}.releaseNotes.title`)}
        description={t(`${NAME}.releaseNotes.description`, { version })}
        onClick={() => openWebPage(webPages.releaseNotes)}
      />
      <SupportRow
        id={`${NAME}.help`}
        icon={BookOpen}
        title={t(`${NAME}.help`)}
        onClick={() => openWebPage(webPages.help)}
      />
      <SupportRow
        id={`${NAME}.feedback`}
        icon={ChatText}
        title={t(`${NAME}.feedback.title`)}
        description={t(`${NAME}.feedback.description`)}
        onClick={() => openWebPage(webPages.feedback)}
      />
      <SupportRow
        id={`${NAME}.licenses`}
        icon={Scales}
        title={t(`${NAME}.licenses`)}
        inside
        onClick={(event) => openSubpage(licenses, event.currentTarget).catch(showError)}
      />
    </>
  );
}

interface SupportProps {
  id: string;
  icon: Icon;
  title: string;
  description?: string;
  /** Opens here, and not in the browser. */
  inside?: boolean;
  onClick: (event: MouseEvent<HTMLButtonElement>) => void;
}

function SupportRow({ id, icon: Glyph, title, description, inside, onClick }: SupportProps) {
  const Arrow = inside ? CaretRight : ArrowUpRight;
  return (
    <div id={id} className={css.support}>
      <button
        type="button"
        aria-labelledby={`${id}.name`}
        aria-describedby={description && `${id}.note`}
        onKeyDown={ignoreHeldKey}
        onClick={onClick}
      >
        <Glyph size={18} aria-hidden />
        <span id={`${id}.name`} className={css.title}>
          {title}
        </span>
        {description && (
          <span id={`${id}.note`} className={css.note}>
            {description}
          </span>
        )}
        <Arrow size={15} aria-hidden className={css.arrow} />
      </button>
    </div>
  );
}
