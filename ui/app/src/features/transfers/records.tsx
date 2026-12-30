import { Menu } from "@goodfiles/kit";
import {
  ArrowSquareOut,
  CheckCircle,
  Copy,
  type Icon,
  Prohibit,
  WarningCircle,
} from "@phosphor-icons/react";
import { type KeyboardEvent, type MouseEvent, memo, useState } from "react";
import { call } from "../../core/bridge";
import { useText } from "../../core/environment";
import { showError } from "../../core/notice";
import { now } from "../../core/params";
import { useListDate } from "../operations/path-text";
import { parentPath } from "../operations/paths";
import type { Task } from "../operations/tasks";
import { openTarget } from "./actions";
import css from "./records.module.css";
import { Route, TaskGlyph } from "./route";
import { useWords } from "./words";

const ENDS: Record<string, { icon: Icon; label: string }> = {
  done: { icon: CheckCircle, label: "transfers.completed" },
  cancelled: { icon: Prohibit, label: "transfers.cancelled" },
  partial: { icon: WarningCircle, label: "transfers.failed" },
  failed: { icon: WarningCircle, label: "transfers.failed" },
};

interface Props {
  task: Task;
  /** The one that the Tab key reaches. */
  stop: boolean;
  onFocus: (task: number) => void;
}

const Record = memo(function Record({ task, stop, onFocus }: Props) {
  const { t, bytes } = useText();
  const words = useWords();
  const date = useListDate();
  const [menu, setMenu] = useState<{ x: number; y: number } | null>(null);
  const { status, endedMs } = task;
  const { source, target, kind } = status.operation;
  const folder = kind === "compress" && target ? parentPath(target) : (target ?? source);
  const end = ENDS[status.state] ?? ENDS.done;
  const name = words.name(status);
  const onContextMenu = (event: MouseEvent<HTMLElement>) => {
    event.preventDefault();
    const box = event.currentTarget.getBoundingClientRect();
    // From the keyboard, the event has no place of its own.
    const byKey = event.button !== 2;
    setMenu(
      byKey ? { x: box.left + 44, y: box.bottom - 8 } : { x: event.clientX, y: event.clientY },
    );
  };
  const onKeyDown = (event: KeyboardEvent) => {
    if (event.key !== "Enter" || event.repeat) return;
    event.preventDefault();
    openTarget(folder);
  };
  if (!end) return null;
  const { icon: Glyph, label } = end;
  return (
    <>
      <li
        className={css.record}
        tabIndex={stop ? 0 : -1}
        onFocus={() => onFocus(status.task)}
        onDoubleClick={() => openTarget(folder)}
        onKeyDown={onKeyDown}
        onContextMenu={onContextMenu}
      >
        <TaskGlyph status={status} size={28} />
        <div className={css.what}>
          <span className={css.name} title={name}>
            {name}
          </span>
          <Route operation={status.operation} />
        </div>
        <span className={css.size}>{status.totalBytes > 0 && bytes(status.totalBytes)}</span>
        <span className={css.date}>{endedMs !== null && date(endedMs, now())}</span>
        <span className={css.state} data-state={status.state} title={t(label)}>
          <Glyph size={18} role="img" aria-label={t(label)} />
        </span>
      </li>
      {menu && folder && (
        <Menu
          label={name}
          anchor={menu}
          start="first"
          onClose={() => setMenu(null)}
          entries={[
            {
              id: "open",
              label: t("transfers.openTarget"),
              icon: ArrowSquareOut,
              onSelect: () => openTarget(folder),
            },
            {
              id: "path",
              label: t("transfers.copyPath"),
              icon: Copy,
              onSelect: () =>
                void call("shell.setClipboardText", { text: target ?? folder }).catch(showError),
            },
          ]}
        />
      )}
    </>
  );
});

/** The arrow keys go from one record to the next. */
export function Records({ tasks }: { tasks: readonly Task[] }) {
  const { t } = useText();
  const [current, setCurrent] = useState<number | null>(null);
  const stop = tasks.find(({ status }) => status.task === current) ?? tasks[0];
  const onKeyDown = (event: KeyboardEvent<HTMLElement>) => {
    if (event.altKey || event.ctrlKey || event.shiftKey || !stop) return;
    const at = tasks.indexOf(stop);
    const last = tasks.length - 1;
    const to = {
      ArrowDown: Math.min(at + 1, last),
      ArrowUp: Math.max(at - 1, 0),
      Home: 0,
      End: last,
    }[event.key];
    if (to === undefined) return;
    event.preventDefault();
    event.currentTarget.querySelectorAll("li")[to]?.focus();
  };
  return (
    <>
      <h2 className={css.title}>{t("transfers.completed")}</h2>
      <ul className={css.records} onKeyDown={onKeyDown}>
        {tasks.map((task) => (
          <Record key={task.status.task} task={task} stop={task === stop} onFocus={setCurrent} />
        ))}
      </ul>
    </>
  );
}
