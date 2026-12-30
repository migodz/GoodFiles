import { Button, EmptyState } from "@goodfiles/kit";
import { ArrowsLeftRight } from "@phosphor-icons/react";
import { useEffect, useMemo, useRef, useState } from "react";
import { useText } from "../../core/environment";
import { focusPage } from "../../core/focus";
import { Page } from "../operations/page";
import { percentOf } from "../operations/progress";
import { type Task, useTasks } from "../operations/tasks";
import { pauseAll, resumeAll } from "./actions";
import { PauseFilled, PlayFilled } from "./icons";
import { MainTask } from "./main-task";
import { transfersOf } from "./model";
import { Problems } from "./problems";
import { Records } from "./records";
import { SpeedLimit } from "./speed-limit";
import { TaskRow } from "./task-row";
import css from "./transfers-page.module.css";
import { useWords } from "./words";

export function TransfersPage() {
  const { t } = useText();
  const { tasks, loaded } = useTasks();
  const { active, open, records } = useMemo(() => transfersOf(tasks), [tasks]);
  const [main, ...others] = active;
  const nothing = loaded && active.length + open.length + records.length === 0;

  // After the press that opened the page; unless someone moves on with the keyboard elsewhere.
  useEffect(() => {
    const has = document.activeElement;
    if (loaded && has !== document.body && !has?.matches(":focus-visible")) focusPage();
  }, [loaded]);

  const summary =
    open.length > 0
      ? t("transfers.summary", { active: active.length, waiting: open.length })
      : active.length > 0 && t("transfers.summaryActive", { count: active.length });
  const allPaused = active.length > 0 && active.every(({ status }) => status.state === "paused");
  return (
    <Page
      title={t("transfers.title")}
      summary={summary}
      actions={
        !nothing && (
          <span className={css.actions}>
            <SpeedLimit />
            {active.length > 0 && (
              <Button
                icon={allPaused ? PlayFilled : PauseFilled}
                onClick={allPaused ? resumeAll : pauseAll}
              >
                {t(allPaused ? "transfers.resumeAll" : "transfers.pauseAll")}
              </Button>
            )}
          </span>
        )
      }
    >
      {nothing ? (
        <EmptyState icon={ArrowsLeftRight} title={t("transfers.empty")}>
          {t("transfers.emptyHint")}
        </EmptyState>
      ) : (
        <div className={css.content}>
          {main && <MainTask task={main} />}
          {others.map((task) => (
            <TaskRow key={task.status.task} task={task} />
          ))}
          {open.map((task) => (
            <Problems key={task.status.task} task={task} />
          ))}
          {records.length > 0 && <Records tasks={records} />}
        </div>
      )}
      <Announcer main={main} />
    </Page>
  );
}

/** Tells screen readers about every quarter of the main task, and how each one ended. */
function Announcer({ main }: { main: Task | undefined }) {
  const { t } = useText();
  const words = useWords();
  const [text, setText] = useState("");
  const last = useRef<{ task: Task; quarter: number } | null>(null);
  useEffect(() => {
    const before = last.current;
    const quarter = Math.floor(percentOf(main?.progress.fraction ?? 0) / 25);
    last.current = main ? { task: main, quarter } : null;
    if (!before) return;
    const { task } = before.task.status;
    const ended = useTasks.getState().tasks.get(task)?.status;
    if (main?.status.task !== task && ended) {
      const { state, failedItems, doneItems } = ended;
      if (state === "done") setText(t("transfers.live.done", { count: doneItems }));
      else if (failedItems > 0) setText(t("transfers.live.failed", { count: failedItems }));
    } else if (main && quarter > before.quarter) {
      setText(t("transfers.live.progress", { percent: words.percent(quarter * 25) }));
    }
  }, [main, t, words]);
  return (
    <span className={css.hidden} role="status">
      {text}
    </span>
  );
}
