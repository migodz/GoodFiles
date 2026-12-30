import { Keys } from "@goodfiles/kit";
import { type KeyboardEvent, useEffect, useRef, useState } from "react";
import { useText } from "../../core/environment";
import css from "./recorder.module.css";
import { type Problem, pressedOf, problemOf } from "./recording";

interface Props {
  /** Name of what the shortcut is for. */
  label: string;
  /** `id` of the hint beside it. */
  describedBy: string;
  /** All keys have been let go. `null` for no shortcut any more. */
  onRecord: (shortcut: string | null) => void;
  /** The combination cannot be used; it goes on listening. */
  onProblem: (problem: Problem | null) => void;
  onCancel: () => void;
}

/** Stands in the place of the keys and waits for new ones. No command runs meanwhile. */
export function Recorder({ label, describedBy, onRecord, onProblem, onCancel }: Props) {
  const { t } = useText();
  const field = useRef<HTMLButtonElement>(null);
  const [shown, setShown] = useState("");
  const down = useRef(new Set<string>());
  const wanted = useRef<string | null>(null);
  useEffect(() => field.current?.focus(), []);

  const onKeyDown = (event: KeyboardEvent) => {
    const { key, code } = event;
    const alone = !event.ctrlKey && !event.altKey && !event.shiftKey && !event.metaKey;
    // Leads to what stands beside it.
    if (key === "Tab" && !event.ctrlKey && !event.altKey) return;
    event.preventDefault();
    event.stopPropagation();
    if (event.repeat) return;
    if (alone && key === "Escape") return onCancel();
    if (alone && key === "Backspace") return onRecord(null);
    down.current.add(code);
    const { shortcut, complete } = pressedOf(event.nativeEvent);
    // A combination stays while its keys are let go one after the other.
    if (complete) wanted.current = shortcut;
    if (complete || wanted.current === null) setShown(shortcut);
  };
  const onKeyUp = (event: KeyboardEvent) => {
    event.preventDefault();
    event.stopPropagation();
    down.current.delete(event.code);
    const { ctrlKey, altKey, shiftKey, metaKey } = event;
    if (down.current.size > 0 && (ctrlKey || altKey || shiftKey || metaKey)) return;
    down.current.clear();
    const shortcut = wanted.current;
    wanted.current = null;
    if (shortcut === null) return setShown("");
    const problem = problemOf(shortcut);
    onProblem(problem);
    if (problem) setShown("");
    else onRecord(shortcut);
  };
  return (
    <button
      ref={field}
      type="button"
      className={css.recorder}
      aria-label={t("settings.shortcuts.recordFor", { name: label })}
      aria-describedby={describedBy}
      onKeyDown={onKeyDown}
      onKeyUp={onKeyUp}
      onBlur={(event) => {
        const row = event.currentTarget.parentElement;
        // What stands beside it belongs to it, and the window itself may lose the keyboard.
        if (!row?.contains(event.relatedTarget)) onCancel();
      }}
    >
      {shown ? <Keys shortcut={shown} /> : t("settings.shortcuts.record")}
    </button>
  );
}
