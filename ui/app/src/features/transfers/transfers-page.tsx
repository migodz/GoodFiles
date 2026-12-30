import { Banner, Button, EmptyState } from "@goodfiles/kit";
import { ArrowClockwise, ArrowsLeftRight, WarningCircle } from "@phosphor-icons/react";
import { Fragment, useEffect, useMemo, useRef, useState } from "react";
import { useText } from "../../core/environment";
import { focusPage } from "../../core/focus";
import { showError } from "../../core/notice";
import { Page } from "../operations/page";
import { isEnded, percentOf } from "../operations/progress";
import { loadTasks, type Task, useTasks } from "../operations/tasks";
import { pauseAll, resumeAll } from "./actions";
import { loadHistory, useHistory } from "./history";
import { PauseFilled, PlayFilled } from "./icons";
import { MainTask } from "./main-task";
import { transfersOf } from "./model";
import { Interruption, Problems } from "./problems";
import { Records } from "./records";
import { SpeedLimit } from "./speed-limit";
import { TaskRow } from "./task-row";
import css from "./transfers-page.module.css";
import { useWords } from "./words";

export function TransfersPage() {
  const { t } = useText();
  const { tasks, loaded, error: tasksError } = useTasks();
  const { active, open } = useMemo(() => transfersOf(tasks), [tasks]);
  const [main, ...others] = active;
  const history = useHistory();
  const error = tasksError ?? history.error;
  const readAgain = () => {
    if (tasksError) loadTasks().catch(showError);
    if (history.error) void loadHistory();
  };
  const empty = active.length + open.length + history.entries.length === 0;
  const nothing = (loaded || tasksError !== null) && history.loaded && empty;

  // Again whenever a transfer ends, or ends in another way after its failures were left out.
  const ended = useTasks(({ tasks: all }) => {
    let ends = "";
    for (const { status } of all.values()) {
      if (isEnded(status.state)) ends += `${status.task} ${status.state} `;
    }
    return ends;
  });
  // biome-ignore lint/correctness/useExhaustiveDependencies: `ended` stands for a new record
  useEffect(() => void loadHistory(), [ended]);

  // After the press that opened the page; unless someone moves on with the keyboard elsewhere.
  useEffect(() => {
    const has = document.activeElement;
    if (loaded && has !== document.body && !has?.matches(":focus-visible")) focusPage();
  }, [loaded]);

  // One that has stopped by itself waits for the reader as well.
  const stopped = active.filter(
    ({ status: { state, paused } }) => state === "paused" && paused && paused.kind !== "user",
  );
  const going = active.length - stopped.length;
  const waiting = open.length + stopped.length;
  const summary =
    waiting === 0
      ? going > 0 && t("transfers.summaryActive", { count: going })
      : going > 0
        ? t("transfers.summary", { active: going, waiting })
        : t("transfers.summaryWaiting", { count: waiting });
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
      {nothing && error ? (
        <EmptyState
          alert
          icon={WarningCircle}
          title={t("transfers.recordsFailed")}
          actions={
            <Button icon={ArrowClockwise} onClick={readAgain}>
              {t("transfers.readAgain")}
            </Button>
          }
        >
          {t(`error.${error.code}`)}
        </EmptyState>
      ) : nothing ? (
        <EmptyState icon={ArrowsLeftRight} title={t("transfers.empty")}>
          {t("transfers.emptyHint")}
        </EmptyState>
      ) : (
        <div className={css.content}>
          {main && <MainTask key={main.status.task} task={main} />}
          {main && <Interruption status={main.status} />}
          {others.map((task) => (
            <Fragment key={task.status.task}>
              <TaskRow task={task} />
              <Interruption status={task.status} />
            </Fragment>
          ))}
          {open.map((task) => (
            <Problems key={task.status.task} task={task} />
          ))}
          {error && (
            <Banner
              alert
              inside
              icon={WarningCircle}
              title={t("transfers.recordsFailed")}
              actions={
                <Button icon={ArrowClockwise} onClick={readAgain}>
                  {t("transfers.readAgain")}
                </Button>
              }
            >
              {t(`error.${error.code}`)}
            </Banner>
          )}
          {history.entries.length > 0 && <Records />}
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
