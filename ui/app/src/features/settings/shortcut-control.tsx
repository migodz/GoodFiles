// Shows a shortcut and changes it. The same for commands and for the one that works everywhere.
import type { MessageValues } from "@goodfiles/i18n";
import { Button, IconButton, Keys, keysText, tip } from "@goodfiles/kit";
import { PencilSimple } from "@phosphor-icons/react";
import { Fragment, type ReactNode, useEffect, useId, useRef, useState } from "react";
import { useText } from "../../core/environment";
import type { CommandSpec } from "../../core/feature";
import { useGlobalShortcut } from "../../core/global-shortcut";
import { notify } from "../../core/notice";
import { type Conflict, conflictOf, fixedName, longestNames } from "../shortcuts/conflicts";
import { assign, assignGlobal } from "../shortcuts/scheme";
import { Recorder } from "./recorder";
import type { Problem } from "./recording";
import css from "./shortcut-control.module.css";

const messages: Record<Problem, string> = {
  key: "settings.shortcuts.invalidCommandKey",
  invalid: "settings.shortcuts.invalid",
  system: "settings.shortcuts.conflictSystem",
  common: "settings.shortcuts.conflictCommon",
  taken: "settings.shortcuts.conflictInUse",
  fixed: "settings.shortcuts.conflictFixed",
};
const globalMessages: Record<Problem, string> = {
  ...messages,
  key: "settings.shortcuts.invalidKey",
  invalid: "settings.shortcuts.invalidGlobal",
};

const HINT = "settings.shortcuts.recordHint";

/** What is wrong with the shortcuts that a row has. */
export interface Trouble {
  /** Message key. */
  text: string;
  values?: MessageValues;
  /** The first one does not work, and the button says so. */
  reassign?: boolean;
}

interface Options {
  /** Of the row. Its name has the id `<id>.name`, its explanation `<id>.note`. */
  id: string;
  /** Name of what the shortcuts are for. */
  label: string;
  /** What they are for; `null` for the search from every application. */
  command: CommandSpec | null;
  /** `undefined` until they are known. */
  shortcuts: readonly string[] | undefined;
  /** What it has by default. */
  usual: readonly string[];
  trouble?: Trouble | null;
  /** Message that says why they cannot be changed. */
  unavailable?: string | false;
}

interface Question extends Conflict {
  next: readonly string[];
  /** Width of the field before it, so that the text beside it has the same lines. */
  room: number;
}
type Phase = "idle" | "recording" | Question;

/** In any order: one that does not work is shown first. */
const isSame = (a: readonly string[], b: readonly string[]) =>
  a.toSorted().join("\n") === b.toSorted().join("\n");

/** Until it is done, the shortcuts before work. */
async function change(
  command: CommandSpec | null,
  next: readonly string[],
): Promise<Problem | null> {
  if (!command) return (await assignGlobal(next[0] ?? null)) ? null : "taken";
  const { shortcut } = useGlobalShortcut.getState();
  const done = assign(command, next);
  // Commands show theirs at once. Only the host needs its time.
  if (shortcut && next.includes(shortcut)) await done;
  return null;
}

export function useShortcutControl(options: Options): {
  /** Takes the place of the explanation of the row. */
  note: ReactNode;
  tone: "warning" | "danger" | undefined;
  control: ReactNode;
} {
  const { id, label, command, shortcuts, usual, trouble, unavailable } = options;
  const everywhere = command === null;
  const text = useText();
  const { t } = text;
  const [phase, setPhase] = useState<Phase>("idle");
  const [storing, setStoring] = useState(false);
  const [problem, setProblem] = useState<Problem | null>(null);
  /** What has the shortcut for good, if that is the problem. */
  const [fixed, setFixed] = useState("");
  const keysId = useId();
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
    const refused = await change(command, next);
    setStoring(false);
    if (live.current) {
      if (refused) {
        setProblem(refused);
        setPhase("recording");
      } else stop(place.current?.contains(document.activeElement) ?? false);
    }
    // Somebody has gone on, and no longer looks here.
    else if (refused) notify({ kind: "error", text: texts[refused] });
    return refused;
  };
  const propose = async (next: readonly string[]) => {
    const conflict = conflictOf(next, command, text);
    if (!conflict) return store(next);
    setProblem(null);
    setPhase({ ...conflict, next, room: place.current?.offsetWidth ?? 0 });
    return null;
  };
  /** Only the first one changes. */
  const record = async (shortcut: string | null) => {
    if (shortcut === null) return propose([]);
    const name = fixedName(shortcut, command, text);
    if (name === null) {
      return propose([shortcut, ...(shortcuts ?? []).slice(1).filter((each) => each !== shortcut)]);
    }
    setFixed(name);
    setProblem("fixed");
    return "fixed" as const;
  };

  const all = shortcuts?.join(" / ") ?? "";
  const described = `${id}.name ${keysId} ${id}.note`;
  const idle = () => {
    const [first, ...more] = shortcuts ?? [];
    return (
      <>
        {first && (
          <span className={css.keys} {...tip(more.length > 0 ? keysText(all) : undefined)}>
            <Keys shortcut={first} />
          </span>
        )}
        {shortcuts && !first && (
          <span id={keysId} className={css.none}>
            {t("settings.shortcuts.notSet")}
          </span>
        )}
        {first && (
          // For the description of the button. The keys are read one by one otherwise.
          <span id={keysId} hidden>
            {t("settings.shortcuts.keys", { keys: keysText(all) })}
          </span>
        )}
        {trouble?.reassign ? (
          <Button size="compact" busy={storing} describedBy={described} onClick={start}>
            {t("settings.shortcuts.reassign")}
          </Button>
        ) : (
          <IconButton
            icon={PencilSimple}
            size={15}
            label={t("settings.shortcuts.edit")}
            // The others are not on screen, and the keyboard cannot get to those that are.
            shortcut={more.length > 0 ? all : undefined}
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
      onGlobal={() => {
        const { shortcut } = useGlobalShortcut.getState();
        if (everywhere) cancel();
        else if (shortcut) void record(shortcut);
      }}
    />
  );
  const question = ({ shortcuts: found, next, room }: Question) => (
    // biome-ignore lint/a11y/noStaticElementInteractions: only watches whether the keyboard leaves
    <span
      className={css.question}
      style={{ minWidth: room }}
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
      {found.map((each, i) => (
        <Fragment key={each}>
          {i > 0 && <span className={css.none}>/</span>}
          <Keys shortcut={each} />
        </Fragment>
      ))}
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

  const conflictText = (names: readonly string[]) => {
    const [name] = names;
    if (names.length === 1)
      return t("settings.shortcuts.conflictInternal", { command: name ?? "" });
    const quoted = names.map((each) => t("settings.shortcuts.quoted", { name: each }));
    const list = new Intl.ListFormat(text.locale).format(quoted);
    return t("settings.shortcuts.conflictSeveral", { commands: list });
  };
  /** Keeps the room of the longest one, so that nothing moves until this is over. */
  const steady = (shown: string) => {
    const { other, fixed: command } = longestNames(text);
    const possible = [HINT, ...Object.values(texts)].map((each) => t(each, { command }));
    const longest = [...possible, conflictText([other])].reduce((a, b) =>
      b.length > a.length ? b : a,
    );
    return (
      <span className={css.steady} data-longest={longest}>
        <span>{shown}</span>
      </span>
    );
  };

  let note: ReactNode;
  let tone: "warning" | "danger" | undefined;
  if (typeof phase === "object") {
    note = steady(conflictText(phase.names));
    tone = "warning";
  } else if (phase === "recording") {
    note = steady(problem ? t(texts[problem], { command: fixed }) : t(HINT));
    if (problem) tone = problem === "invalid" || problem === "key" ? "danger" : "warning";
  } else if (trouble) {
    note = t(trouble.text, trouble.values);
    tone = "warning";
  }
  const control = (
    <span ref={place} className={css.control}>
      {phase === "idle" ? idle() : phase === "recording" ? recorder() : question(phase)}
    </span>
  );
  return { note, tone, control };
}
