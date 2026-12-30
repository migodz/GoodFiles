import { Button, Keys } from "@goodfiles/kit";
import { type KeyboardEvent, useEffect, useRef, useState } from "react";
import { on } from "../../core/bridge";
import { useText } from "../../core/environment";
import css from "./recorder.module.css";
import { heldOf, isUsable, type Problem, pressedOf, problemOf, startRecording } from "./recording";

interface Props {
  /** Name of what the shortcut is for. */
  label: string;
  /** `id` of the hint beside it. */
  describedBy: string;
  /** The shortcut works in every application, not only here. */
  everywhere?: boolean;
  /**
   * All keys have been let go. `null` for no shortcut any more. The keys stay on screen until it
   * is stored. With an answer it goes on listening, if it is still there.
   */
  onRecord: (shortcut: string | null) => Promise<Problem | null>;
  /** The combination cannot be used. */
  onProblem: (problem: Problem | null) => void;
  onCancel: () => void;
  /** Goes back to what it has by default. Left out when it has that now. */
  onRestore?: (() => Promise<Problem | null>) | undefined;
  /** The keys that work everywhere were pressed. They never reach the page. */
  onGlobal: () => void;
}

/** Stands in the place of the keys and waits for new ones. No command runs meanwhile. */
export function Recorder(props: Props) {
  const { label, describedBy, everywhere = false, onRecord, onProblem, onCancel } = props;
  const { onRestore, onGlobal } = props;
  const { t } = useText();
  const field = useRef<HTMLButtonElement>(null);
  const [shown, setShown] = useState("");
  /** Codes of the keys that are down, without those that only change others. */
  const down = useRef(new Set<string>());
  const wanted = useRef<string | null>(null);
  const global = useRef(onGlobal);
  global.current = onGlobal;
  const [storing, setStoring] = useState(false);
  useEffect(() => {
    field.current?.focus();
    const stop = startRecording();
    const quit = on("shell.globalShortcutPressed", () => global.current());
    return () => {
      stop();
      quit();
    };
  }, []);

  const store = async (change: () => Promise<Problem | null>) => {
    // The button beside it may go.
    field.current?.focus();
    setStoring(true);
    const problem = await change();
    setStoring(false);
    if (problem) setShown("");
  };
  const onKeyDown = (event: KeyboardEvent) => {
    const { key, code } = event;
    const alone = !event.ctrlKey && !event.altKey && !event.shiftKey && !event.metaKey;
    // Leads to what stands beside it.
    if (key === "Tab" && !event.ctrlKey && !event.altKey) return;
    event.preventDefault();
    event.stopPropagation();
    if (event.repeat || storing) return;
    if (alone && key === "Escape") return onCancel();
    if (alone && key === "Backspace") return void store(() => onRecord(null));
    const { shortcut, complete } = pressedOf(event.nativeEvent);
    if (complete && !isUsable(event.nativeEvent, everywhere)) return onProblem("key");
    if (complete) {
      // The news that a key was let go can get lost. Then it does not count any more.
      if (wanted.current !== shortcut) down.current.clear();
      down.current.add(code);
      wanted.current = shortcut;
    }
    // A combination stays while its keys are let go one after the other.
    if (complete || wanted.current === null) setShown(shortcut);
  };
  const onKeyUp = (event: KeyboardEvent) => {
    event.preventDefault();
    event.stopPropagation();
    down.current.delete(event.code);
    if (storing) return;
    const held = heldOf(event);
    if (wanted.current === null) setShown(held);
    if (down.current.size > 0 || held || wanted.current === null) return;
    const shortcut = wanted.current;
    wanted.current = null;
    const problem = problemOf(shortcut, { everywhere });
    onProblem(problem);
    if (problem) setShown("");
    else void store(() => onRecord(shortcut));
  };
  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: only watches whether the keyboard leaves
    <span
      className={css.both}
      onKeyDown={(event) => {
        if (event.key !== "Escape") return;
        event.preventDefault();
        event.stopPropagation();
        if (!storing) onCancel();
      }}
      onBlur={({ currentTarget, relatedTarget }) => {
        if (!currentTarget.contains(relatedTarget)) onCancel();
      }}
    >
      <button
        ref={field}
        type="button"
        className={css.recorder}
        aria-label={t("settings.shortcuts.recordFor", { name: label })}
        aria-describedby={describedBy}
        aria-busy={storing || undefined}
        onKeyDown={onKeyDown}
        onKeyUp={onKeyUp}
      >
        {shown ? <Keys shortcut={shown} /> : t("settings.shortcuts.record")}
      </button>
      {onRestore && (
        <Button variant="ghost" busy={storing} onClick={() => void store(onRestore)}>
          {t("settings.shortcuts.restore")}
        </Button>
      )}
    </span>
  );
}
