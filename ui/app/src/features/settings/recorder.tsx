import { Keys } from "@goodfiles/kit";
import { type KeyboardEvent, useEffect, useRef, useState } from "react";
import { useText } from "../../core/environment";
import css from "./recorder.module.css";
import { heldOf, type Problem, pressedOf, problemOf } from "./recording";

interface Props {
  /** Name of what the shortcut is for. */
  label: string;
  /** `id` of the hint beside it. */
  describedBy: string;
  /** The shortcut works in every application, not only here. */
  everywhere?: boolean;
  /**
   * All keys have been let go. `null` for no shortcut any more. The keys stay on screen until it
   * is stored, and with an answer it goes on listening.
   */
  onRecord: (shortcut: string | null) => Promise<Problem | null>;
  /** The combination cannot be used. */
  onProblem: (problem: Problem | null) => void;
  onCancel: () => void;
}

/** Stands in the place of the keys and waits for new ones. No command runs meanwhile. */
export function Recorder(props: Props) {
  const { label, describedBy, everywhere = false, onRecord, onProblem, onCancel } = props;
  const { t } = useText();
  const field = useRef<HTMLButtonElement>(null);
  const [shown, setShown] = useState("");
  const down = useRef(new Set<string>());
  const wanted = useRef<string | null>(null);
  const [storing, setStoring] = useState(false);
  useEffect(() => field.current?.focus(), []);

  const store = async (shortcut: string | null) => {
    setStoring(true);
    const problem = await onRecord(shortcut);
    setStoring(false);
    onProblem(problem);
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
    if (alone && key === "Backspace") return void store(null);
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
    if (storing) return;
    const held = heldOf(event);
    if (wanted.current === null) setShown(held);
    if (down.current.size > 0 || held || wanted.current === null) return;
    const shortcut = wanted.current;
    wanted.current = null;
    const problem = problemOf(shortcut, { everywhere });
    onProblem(problem);
    if (problem) setShown("");
    else void store(shortcut);
  };
  return (
    <button
      ref={field}
      type="button"
      className={css.recorder}
      aria-label={t("settings.shortcuts.recordFor", { name: label })}
      aria-describedby={describedBy}
      aria-busy={storing || undefined}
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
