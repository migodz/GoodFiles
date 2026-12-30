import { Button, IconButton, Keys } from "@goodfiles/kit";
import { PencilSimple } from "@phosphor-icons/react";
import { useEffect, useRef, useState } from "react";
import { create } from "zustand";
import { call, HostError } from "../../core/bridge";
import { useText } from "../../core/environment";
import { showError, showNotice } from "../../core/notice";
import css from "./global-shortcut.module.css";
import { Recorder } from "./recorder";
import type { Problem } from "./recording";
import { SettingRow } from "./rows";

interface State {
  /** `undefined` until it is read. */
  shortcut: string | null | undefined;
  /** False when another application has it. */
  active: boolean;
  /** Message that says why it could not be read. */
  unavailable: string | false;
}

const useGlobalShortcut = create<State>(() => ({
  shortcut: undefined,
  active: true,
  unavailable: false,
}));

async function read(): Promise<void> {
  try {
    useGlobalShortcut.setState({ ...(await call("shell.globalShortcut")), unavailable: false });
  } catch (error) {
    const code = error instanceof HostError ? error.info.code : "internal";
    useGlobalShortcut.setState({ unavailable: `error.${code}` });
  }
}

/** Until it is stored, the one before works. Says when another application has the new one. */
async function setGlobalShortcut(shortcut: string | null): Promise<Problem | null> {
  try {
    await call("shell.setGlobalShortcut", { shortcut });
  } catch (error) {
    if (error instanceof HostError && error.info.code === "alreadyExists") return "taken";
    showError(error, "notice.settingNotSaved");
    return null;
  }
  useGlobalShortcut.setState({ shortcut, active: true });
  await read();
  return null;
}

const USUAL = "Ctrl+Alt+F";

const messages: Record<Problem, string> = {
  key: "settings.shortcuts.invalidKey",
  invalid: "settings.shortcuts.invalidGlobal",
  system: "settings.shortcuts.conflictSystem",
  common: "settings.shortcuts.conflictCommon",
  taken: "settings.shortcuts.conflictInUse",
};

const HINT = "settings.shortcuts.recordHint";

/** Takes as much room as the longest one, so that nothing moves when the text changes. */
const steady = (text: string, all: readonly string[]) => (
  <span className={css.steady} data-longest={all.reduce((a, b) => (b.length > a.length ? b : a))}>
    <span>{text}</span>
  </span>
);

/** The shortcut that works in every application. The host keeps it. */
export function GlobalShortcut({ name }: { name: string }) {
  const { t } = useText();
  const { shortcut, active, unavailable } = useGlobalShortcut();
  const [recording, setRecording] = useState(false);
  const [storing, setStoring] = useState(false);
  const [problem, setProblem] = useState<Problem | null>(null);
  const row = useRef<HTMLSpanElement>(null);
  /** Also known to what began earlier. */
  const live = useRef(false);
  live.current = recording;
  const back = useRef(false);
  useEffect(() => void read(), []);
  useEffect(() => {
    if (recording || !back.current) return;
    back.current = false;
    row.current?.querySelector("button")?.focus();
  }, [recording]);

  const stop = (keepsKeyboard: boolean) => {
    back.current = keepsKeyboard;
    setProblem(null);
    setRecording(false);
  };
  const note = recording
    ? steady(
        t(problem ? messages[problem] : HINT),
        [HINT, ...Object.values(messages)].map((id) => t(id)),
      )
    : active || !shortcut
      ? undefined
      : t("settings.shortcuts.conflictGlobal");
  return (
    <SettingRow
      name={name}
      note={note}
      tone={
        problem === "invalid" || problem === "key"
          ? "danger"
          : problem || (!recording && note)
            ? "warning"
            : undefined
      }
      disabled={Boolean(unavailable)}
    >
      <span ref={row} className={css.keys}>
        {recording ? (
          <Recorder
            everywhere
            usual={shortcut === USUAL ? undefined : USUAL}
            label={t(`${name}.title`)}
            describedBy={`${name}.note`}
            onProblem={setProblem}
            onCancel={() => stop(document.activeElement !== document.body)}
            onRecord={async (next) => {
              setStoring(true);
              const refused = await setGlobalShortcut(next);
              setStoring(false);
              if (live.current) {
                if (refused) setProblem(refused);
                else stop(row.current?.contains(document.activeElement) ?? false);
              }
              // Somebody has gone on, and no longer looks here.
              else if (refused) showNotice({ kind: "error", text: messages[refused] });
              return refused;
            }}
          />
        ) : (
          <>
            {shortcut && <Keys shortcut={shortcut} />}
            {shortcut === null && (
              <span className={css.none}>{t("settings.shortcuts.notSet")}</span>
            )}
            {active || !shortcut ? (
              <IconButton
                icon={PencilSimple}
                size={15}
                label={t("settings.shortcuts.edit")}
                describedBy={unavailable ? undefined : `${name}.note`}
                aria-busy={storing || undefined}
                disabled={Boolean(unavailable)}
                reason={unavailable ? t(unavailable) : undefined}
                onClick={() => setRecording(true)}
              />
            ) : (
              <Button size="compact" busy={storing} onClick={() => setRecording(true)}>
                {t("settings.shortcuts.reassign")}
              </Button>
            )}
          </>
        )}
      </span>
    </SettingRow>
  );
}
