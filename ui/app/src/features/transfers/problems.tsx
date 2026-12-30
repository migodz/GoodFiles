import type { ErrorInfo, OperationStatus } from "@goodfiles/contracts";
import { Banner, Button } from "@goodfiles/kit";
import { ArrowClockwise, ShieldCheck, WarningCircle } from "@phosphor-icons/react";
import { useEffect, useState } from "react";
import { call } from "../../core/bridge";
import { useText } from "../../core/environment";
import { showError } from "../../core/notice";
import type { Task } from "../operations/tasks";
import { elevateTask, retryTask } from "./actions";
import { type Problem, problemsOf, verbOf } from "./model";
import css from "./problems.module.css";

/** What has to be decided or done about an operation, one below the other. */
export function Problems({ task }: { task: Task }) {
  const { status } = task;
  return problemsOf(status).map((problem) => (
    <ProblemBanner key={problem.kind} problem={problem} status={status} />
  ));
}

function ProblemBanner({ problem, status }: { problem: Problem; status: OperationStatus }) {
  const { t } = useText();
  const [open, setOpen] = useState(false);
  const [asking, setAsking] = useState(false);
  const { task, operation, doneItems } = status;
  const moves = verbOf(status) === "move";
  switch (problem.kind) {
    case "conflicts": {
      const name = operation.sample ?? "";
      return (
        <div className={css.problem}>
          <Banner
            inside
            tone="warning"
            icon={WarningCircle}
            title={t(moves ? "transfers.conflictsMove" : "transfers.conflicts", {
              count: problem.count,
              name,
            })}
          >
            {doneItems > 0 &&
              t(moves ? "transfers.othersMoved" : "transfers.othersCopied", { count: doneItems })}
          </Banner>
        </div>
      );
    }
    case "elevation":
      return (
        <div className={css.problem}>
          <Banner
            inside
            tone="warning"
            icon={WarningCircle}
            title={t("transfers.needsElevation", { count: problem.count })}
            actions={
              <Button
                variant="primary"
                icon={ShieldCheck}
                busy={asking}
                onClick={() => {
                  setAsking(true);
                  void elevateTask(task).finally(() => setAsking(false));
                }}
              >
                {t("transfers.elevate")}
              </Button>
            }
          >
            {t("transfers.needsElevationHint")}
          </Banner>
        </div>
      );
    case "verification":
      return (
        <div className={css.problem}>
          <Banner
            inside
            tone="danger"
            icon={WarningCircle}
            title={t("transfers.differs", { name: problem.name })}
            actions={
              <Button variant="primary" icon={ArrowClockwise} onClick={() => void retryTask(task)}>
                {t("transfers.copyAgain")}
              </Button>
            }
          />
        </div>
      );
    default:
      return (
        <div className={css.problem}>
          <Banner
            inside
            tone="danger"
            icon={WarningCircle}
            title={t(moves ? "transfers.notMoved" : "transfers.notCopied", {
              count: problem.count,
            })}
            actions={
              <Button aria-expanded={open} onClick={() => setOpen(!open)}>
                {t(open ? "transfers.hideDetails" : "transfers.showDetails")}
              </Button>
            }
          />
          {open && <Failures status={status} />}
        </div>
      );
  }
}

/** Read in parts of this size. */
const PART = 100;

function Failures({ status }: { status: OperationStatus }) {
  const { t } = useText();
  const { task, failedItems } = status;
  const [items, setItems] = useState<readonly ErrorInfo[]>(status.failures);
  const more = () =>
    call("ops.failures", { task, offset: items.length, limit: PART }).then(
      (answer) => setItems([...items, ...answer.items]),
      showError,
    );
  return (
    <>
      <ul className={css.failures}>
        {items.map((failure) => (
          <Failure key={failure.path ?? failure.code} failure={failure} />
        ))}
      </ul>
      <div className={css.actions}>
        <Button icon={ArrowClockwise} onClick={() => void retryTask(task)}>
          {t("transfers.retryAll")}
        </Button>
        {items.length < failedItems && (
          <Button variant="ghost" onClick={() => void more()}>
            {t("transfers.moreFailures", { count: failedItems - items.length })}
          </Button>
        )}
      </div>
    </>
  );
}

function Failure({ failure: { path, code } }: { failure: ErrorInfo }) {
  const { t } = useText();
  const [app, setApp] = useState<string | null>(null);
  useEffect(() => {
    if (code !== "inUse" || !path) return;
    let wanted = true;
    call("ops.blockers", { paths: [path] }).then(
      ({ apps }) => wanted && setApp(apps[0]?.name ?? null),
      // The reason without a name is enough.
      () => undefined,
    );
    return () => {
      wanted = false;
    };
  }, [path, code]);
  const name = path?.split("\\").at(-1) ?? "";
  return (
    <li>
      <span className={css.name} title={path}>
        {name}
      </span>
      <span className={css.reason}>
        {app ? t("transfers.usedBy", { app }) : t(`error.${code}`)}
      </span>
    </li>
  );
}
