import { ProgressBar, tip } from "@goodfiles/kit";
import { memo } from "react";
import { percentOf } from "../operations/progress";
import type { Task } from "../operations/tasks";
import { OperationGlyph, Route } from "./route";
import { TaskButtons } from "./task-buttons";
import { useTaskMenu } from "./task-menu";
import css from "./task-row.module.css";
import { useWords } from "./words";

export const TaskRow = memo(function TaskRow({ task }: { task: Task }) {
  const words = useWords();
  const { status, progress } = task;
  const { fraction } = progress;
  const name = words.name(status.operation, status.totalItems);
  const [openMenu, menu] = useTaskMenu(status, name);
  return (
    <section className={css.row} aria-label={name} onContextMenu={openMenu}>
      <OperationGlyph operation={status.operation} size={28} />
      <div className={css.what}>
        <span className={css.name} {...tip(name, { cut: true })}>
          {name}
        </span>
        <Route operation={status.operation} />
      </div>
      <div className={css.progress}>
        <div className={css.numbers}>
          <span className={css.note}>{words.note(task, true)}</span>
          {fraction !== null && <span>{words.percent(percentOf(fraction))}</span>}
        </div>
        {status.state !== "queued" && (
          <ProgressBar
            value={fraction}
            state={status.state === "paused" ? "paused" : "running"}
            label={name}
          />
        )}
      </div>
      <TaskButtons status={status} />
      {menu}
    </section>
  );
});
