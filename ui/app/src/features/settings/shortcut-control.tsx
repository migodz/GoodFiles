// Shows a shortcut and changes it. The same for commands and for the one that works everywhere.
import { Button, IconButton, Keys, keysText, tip } from "@goodfiles/kit";
import { PencilSimple } from "@phosphor-icons/react";
import { type ReactNode, useEffect, useRef, useState } from "react";
import { useText } from "../../core/environment";
import { showNotice } from "../../core/notice";
import { Recorder } from "./recorder";
import type { Problem } from "./recording";
import css from "./shortcut-control.module.css";

const messages: Record<Problem, string> = {
  key: "settings.shortcuts.invalidCommandKey",
  invalid: "settings.shortcuts.invalid",
  system: "settings.shortcuts.conflictSystem",
  common: "settings.shortcuts.conflictCommon",
  taken: "settings.shortcuts.conflictInUse",
};
const globalMessages: Record<Problem, string> = {
  ...messages,
  key: "settings.shortcuts.invalidKey",
  invalid: "settings.shortcuts.invalidGlobal",
};

const HINT = "settings.shortcuts.recordHint";

/** Takes as much room as the longest one, so that nothing moves when the text changes. */
const steady = (text: string, all: readonly string[]) => (
  <span className={css.steady} data-longest={all.reduce((a, b) => (b.length > a.length ? b : a))}>
    <span>{text}</span>
  </span>
);

/** Something else has one of the new shortcuts. */
export interface Conflict {
  shortcut: string;
  /** What has it. */
  name: string;
}

interface Options {
  /** Of the row. Its name has the id `<id>.name`, its explanation `<id>.note`. */
  id: string;
  /** Name of what the shortcuts are for. */
  label: string;
  /** `undefined` until they are known. */
  shortcuts: readonly string[] | undefined;
  /** What it has by default. */
  usual: readonly string[];
  /** Works in every application, not only here. */
  everywhere?: boolean;
  /** Asked before a change. */
  conflictOf: (next: readonly string[]) => Conflict | null;
  /** Takes the shortcuts away from what has them. Until it is done, the ones before work. */
  change: (next: readonly string[]) => Promise<Problem | null>;
  /** The keys that work everywhere were pressed while waiting for new ones. */
  onGlobal?: (record: (shortcut: string) => void) => void;
  /** What is wrong with the ones that it has. */
  trouble?: Problem | "inactive" | null;
  /** Message that says why they cannot be changed. */
  unavailable?: string | false;
}

type Phase = "idle" | "recording" | (Conflict & { next: readonly string[] });

const isSame = (a: readonly string[], b: readonly string[]) => a.join("\n") === b.join("\n");

export function useShortcutControl(options: Options): {
  /** Takes the place of the explanation of the row. */
  note: ReactNode;
  tone: "warning" | "danger" | undefined;
  control: ReactNode;
} {
  const { id, label, shortcuts, usual, everywhere = false, trouble, unavailable } = options;
  const { t } = useText();
  const [phase, setPhase] = useState<Phase>("idle");
  const [storing, setStoring] = useState(false);
  const [problem, setProblem] = useState<Problem | null>(null);
  const place = useRef<HTMLSpanElement>(null);
  /** Also known to what began earlier. */
  const live = useRef(false);
  live.current = phase !== "idle";
  const back = useRef(false);
  useEffect(() => {
    if (phase === "idle" && back.current) place.current?.querySelector("button")?.focus();
    back.current = false;
    if (typeof phase === "object")
      place.current?.querySelector<HTMLElement>("[data-save]")?.focus();
  }, [phase]);

  const stop = (keepsKeyboard: boolean) => {
    back.current = keepsKeyboard;
    setProblem(null);
    setPhase("idle");
  };
  const cancel = () => stop(document.activeElement !== document.body);
  const start = () => {
    setProblem(null);
    setPhase("recording");
  };
  const texts = everywhere ? globalMessages : messages;

  const store = async (next: readonly string[]) => {
    setStoring(true);
    const refused = await options.change(next);
    setStoring(false);
    if (live.current) {
      if (refused) {
        setProblem(refused);
        setPhase("recording");
      } else stop(place.current?.contains(document.activeElement) ?? false);
    }
    // Somebody has gone on, and no longer looks here.
    else if (refused) showNotice({ kind: "error", text: texts[refused] });
    return refused;
  };
  const propose = async (next: readonly string[]) => {
    const conflict = options.conflictOf(next);
    if (!conflict) return store(next);
    setProblem(null);
    setPhase({ ...conflict, next });
    return null;
  };
  /** Only the first one changes. */
  const record = (shortcut: string | null) =>
    propose(
      shortcut === null
        ? []
        : [shortcut, ...(shortcuts ?? []).slice(1).filter((each) => each !== shortcut)],
    );

  const described = `${id}.name ${id}.note`;
  const idle = () => {
    const [first, ...more] = shortcuts ?? [];
    return (
      <>
        {first && (
          <span
            className={css.keys}
            {...tip(more.length > 0 ? shortcuts?.map(keysText).join(" / ") : undefined)}
          >
            <Keys shortcut={first} />
          </span>
        )}
        {shortcuts && !first && <span className={css.none}>{t("settings.shortcuts.notSet")}</span>}
        {trouble === "inactive" ? (
          <Button size="compact" busy={storing} describedBy={described} onClick={start}>
            {t("settings.shortcuts.reassign")}
          </Button>
        ) : (
          <IconButton
            icon={PencilSimple}
            size={15}
            label={t("settings.shortcuts.edit")}
            describedBy={unavailable ? undefined : described}
            disabled={Boolean(unavailable)}
            reason={unavailable ? t(unavailable) : undefined}
            aria-busy={storing || undefined}
            onClick={start}
          />
        )}
      </>
    );
  };
  const recorder = () => (
    <Recorder
      everywhere={everywhere}
      label={label}
      describedBy={`${id}.note`}
      onProblem={setProblem}
      onCancel={cancel}
      onRecord={record}
      onRestore={isSame(shortcuts ?? [], usual) ? undefined : () => propose(usual)}
      onGlobal={() =>
        options.onGlobal ? options.onGlobal((shortcut) => void record(shortcut)) : cancel()
      }
    />
  );
  const question = ({ shortcut, next }: Conflict & { next: readonly string[] }) => (
    // biome-ignore lint/a11y/noStaticElementInteractions: only watches whether the keyboard leaves
    <span
      className={css.question}
      onKeyDown={(event) => {
        if (event.key !== "Escape") return;
        event.preventDefault();
        event.stopPropagation();
        if (!storing) cancel();
      }}
      onBlur={({ currentTarget, relatedTarget }) => {
        if (!storing && !currentTarget.contains(relatedTarget)) cancel();
      }}
    >
      <Keys shortcut={shortcut} />
      <Button size="compact" onClick={() => storing || cancel()}>
        {t("settings.shortcuts.cancel")}
      </Button>
      <Button
        size="compact"
        variant="primary"
        busy={storing}
        describedBy={described}
        data-save
        onClick={() => void store(next)}
      >
        {t("settings.shortcuts.save")}
      </Button>
    </span>
  );

  let note: ReactNode;
  let tone: "warning" | "danger" | undefined;
  if (typeof phase === "object") {
    note = t("settings.shortcuts.conflictInternal", { command: phase.name });
    tone = "warning";
  } else if (phase === "recording") {
    const all = [HINT, ...Object.values(texts)].map((each) => t(each));
    note = steady(t(problem ? texts[problem] : HINT), all);
    if (problem) tone = problem === "invalid" || problem === "key" ? "danger" : "warning";
  } else if (trouble) {
    note = t(trouble === "inactive" ? "settings.shortcuts.conflictGlobal" : texts[trouble]);
    tone = "warning";
  }
  const control = (
    <span ref={place} className={css.control}>
      {phase === "idle" ? idle() : phase === "recording" ? recorder() : question(phase)}
    </span>
  );
  return { note, tone, control };
}
