import { ProgressBar, tip } from "@goodfiles/kit";
import { useText } from "../../core/environment";
import { MiddleName } from "../operations/middle-name";
import { percentOf } from "../operations/progress";
import type { Task } from "../operations/tasks";
import css from "./main-task.module.css";
import { verbOf } from "./model";
import { OperationGlyph, Route } from "./route";
import { SpeedChart } from "./speed-chart";
import { TaskButtons } from "./task-buttons";
import { useTaskMenu } from "./task-menu";
import { useWords } from "./words";

/** The task that was started first, with the course of its speed. */
export function MainTask({ task }: { task: Task }) {
  const { t } = useText();
  const words = useWords();
  const { status, progress } = task;
  const { fraction } = progress;
  const paused = status.state === "paused";
  const known = fraction !== null;
  const name = words.name(status.operation, status.totalItems);
  const [openMenu, menu] = useTaskMenu(status, name);
  return (
    <section className={css.card} aria-label={name} onContextMenu={openMenu}>
      <div className={css.head}>
        <OperationGlyph operation={status.operation} size={36} />
        <div className={css.what}>
          <h2 className={css.name} {...tip(name, { cut: true })}>
            {name}
          </h2>
          <Route operation={status.operation} />
        </div>
        <div className={css.how}>
          {known && <span className={css.percent}>{words.percent(percentOf(fraction))}</span>}
          <span className={css.left}>{words.note(task)}</span>
        </div>
        <TaskButtons status={status} large />
      </div>
      {menu}
      <SpeedChart curve={progress.curve} fraction={fraction} paused={paused} />
      <dl className={css.facts}>
        {status.state === "preparing" && (
          <div className={css.searching}>
            <ProgressBar value={null} />
          </div>
        )}
        {status.bytesPerSecond > 0 && (
          <Fact name={t("transfers.speed")}>{words.speed(status.bytesPerSecond)}</Fact>
        )}
        {known && status.totalBytes > 0 && (
          <Fact name={t("transfers.completed")}>{words.sizes(status)}</Fact>
        )}
        {known && status.totalItems > 1 && (
          <Fact name={t("transfers.items")}>{words.items(status)}</Fact>
        )}
        {status.current && !paused && (
          <div className={css.current}>
            <dt>
              {t(
                status.state === "verifying"
                  ? "transfers.current.verify"
                  : `transfers.current.${verbOf(status.operation.kind) ?? "copy"}`,
              )}
            </dt>
            <dd>
              <MiddleName name={status.current.split("\\").at(-1) ?? ""} />
            </dd>
          </div>
        )}
      </dl>
    </section>
  );
}

const Fact = ({ name, children }: { name: string; children: string }) => (
  <div>
    <dt>{name}</dt>
    <dd>{children}</dd>
  </div>
);
