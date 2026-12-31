import type { ItemFailure, OperationKind, OperationStatus } from "@goodfiles/contracts";
import { Banner, Button, IconButton } from "@goodfiles/kit";
import {
  ArrowClockwise,
  CloudSlash,
  FolderOpen,
  type Icon,
  Play,
  ShieldCheck,
  WarningCircle,
  X,
} from "@phosphor-icons/react";
import { type ReactNode, useEffect, useState } from "react";
import { call } from "../../core/bridge";
import { useText } from "../../core/environment";
import { showError } from "../../core/notice";
import { useSettings } from "../../core/settings";
import { reviewConflicts } from "../operations/conflict/store";
import { MiddleName } from "../operations/middle-name";
import { useFolderLabel } from "../operations/path-text";
import { allFailures } from "../operations/perform";
import { isNotReplaced } from "../operations/results";
import type { Task } from "../operations/tasks";
import { changeTarget, elevate, resumeTask, retry, skip } from "./actions";
import { type Problem, problemsOf, verbOf } from "./model";
import css from "./problems.module.css";

/** What has to be decided or done about an operation, one below the other. */
export function Problems({ task: { status } }: { task: Task }) {
  const mayElevate = useSettings((all) => all["settings.protectedFolders"] !== "never");
  return problemsOf(status, mayElevate).map((problem) => (
    <ProblemBanner key={problem.kind} problem={problem} status={status} />
  ));
}

interface BannerProps {
  tone: "warning" | "danger";
  title: string;
  icon?: Icon;
  children?: ReactNode;
  action?: ReactNode;
  below?: ReactNode;
}

const Note = ({ tone, title, icon = WarningCircle, children, action, below }: BannerProps) => (
  <div className={css.problem}>
    <Banner inside tone={tone} icon={icon} title={title} actions={action}>
      {children}
    </Banner>
    {below}
  </div>
);

const nameOf = ({ error }: ItemFailure) => error.path?.split("\\").at(-1) ?? "";

function ProblemBanner({ problem, status }: { problem: Problem; status: OperationStatus }) {
  const { t } = useText();
  const [open, setOpen] = useState(false);
  const [asking, setAsking] = useState(false);
  const { task, operation, doneItems } = status;
  const moves = verbOf(operation.kind) === "move";
  switch (problem.kind) {
    case "conflicts": {
      const values = { count: problem.count, name: operation.sample ?? "" };
      return (
        <Note
          tone="warning"
          title={t(moves ? "transfers.conflictsMove" : "transfers.conflicts", values)}
          action={
            <Button variant="primary" onClick={() => void reviewConflicts(task)}>
              {t("transfers.review")}
            </Button>
          }
        >
          {doneItems > 0 &&
            t(moves ? "transfers.othersMoved" : "transfers.othersCopied", { count: doneItems })}
        </Note>
      );
    }
    case "elevation": {
      const all = problem.count > problem.failures.length;
      const ids = all ? null : problem.failures.map(({ id }) => id);
      const ask = () => {
        setAsking(true);
        void elevate(task, ids).finally(() => setAsking(false));
      };
      return (
        <Note
          tone="warning"
          title={t("transfers.needsElevation", { count: problem.count })}
          action={
            <Button variant="primary" icon={ShieldCheck} busy={asking} onClick={ask}>
              {t("transfers.elevate")}
            </Button>
          }
        >
          {t("transfers.needsElevationHint")}
        </Note>
      );
    }
    case "verification": {
      const { failure } = problem;
      return (
        <Note
          tone="danger"
          title={t("transfers.differs", { name: nameOf(failure) })}
          action={
            <Button
              variant="primary"
              icon={ArrowClockwise}
              onClick={() => void retry(task, [failure.id])}
            >
              {t("transfers.copyAgain")}
            </Button>
          }
        />
      );
    }
    default: {
      const verb = verbOf(operation.kind) ?? "copy";
      return (
        <Note
          tone="danger"
          title={t(`transfers.not.${verb}`, { count: problem.count })}
          action={
            <Button aria-expanded={open} onClick={() => setOpen(!open)}>
              {t(open ? "transfers.hideDetails" : "transfers.showDetails")}
            </Button>
          }
          below={open && <Failures status={status} others={problem.others} />}
        />
      );
    }
  }
}

/** Read in parts of this size. */
const PART = 100;

function Failures({ status, others }: { status: OperationStatus; others: ReadonlySet<number> }) {
  const { t } = useText();
  const { task, failedItems, failures } = status;
  /** Those after the ones that the status contains. */
  const [more, setMore] = useState<readonly ItemFailure[]>([]);
  /** The status forgets its own, but not those that were read afterwards. */
  const [left, setLeft] = useState<ReadonlySet<number>>(new Set());
  const known = new Set(failures.map(({ id }) => id));
  const read = [...failures, ...more.filter(({ id }) => !known.has(id) && !left.has(id))];
  const items = read.filter(({ id }) => !others.has(id));
  const rest = failedItems - read.length;
  const retryAll = async () => {
    const all = await allFailures(status);
    await retry(
      task,
      all.map(({ id }) => id).filter((id) => !others.has(id)),
    );
  };
  const readMore = () =>
    call("ops.failures", { task, offset: read.length, limit: PART }).then(
      (answer) => setMore([...more, ...answer.items]),
      showError,
    );
  return (
    <>
      <ul className={css.failures}>
        {items.map((failure) => (
          <Failure
            key={failure.id}
            task={task}
            failure={failure}
            isReplacing={isNotReplaced(status, failure)}
            onDealt={() => setLeft((ids) => new Set(ids).add(failure.id))}
          />
        ))}
      </ul>
      {(items.length > 1 || rest > 0) && (
        <div className={css.actions}>
          <Button icon={ArrowClockwise} onClick={() => void retryAll().catch(showError)}>
            {t("transfers.retryAll")}
          </Button>
          {rest > 0 && (
            <Button variant="ghost" onClick={() => void readMore()}>
              {t("transfers.moreFailures", { count: rest })}
            </Button>
          )}
        </div>
      )}
    </>
  );
}

interface FailureProps {
  task: number;
  failure: ItemFailure;
  /** The recycle bin does not take what is in its way. */
  isReplacing: boolean;
  onDealt: () => void;
}

function Failure({ task, failure, isReplacing, onDealt }: FailureProps) {
  const { t } = useText();
  const [app, setApp] = useState<string | null>(null);
  const { path, code } = failure.error;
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
  const name = nameOf(failure);
  return (
    <li>
      <span className={css.name}>
        <MiddleName name={name} path={path} />
      </span>
      <span className={css.reason}>
        {app
          ? t("transfers.usedBy", { app })
          : t(isReplacing ? "operations.notReplaced" : `error.${code}`)}
      </span>
      <IconButton
        icon={ArrowClockwise}
        size={16}
        label={t("transfers.retryName", { name })}
        onClick={() => void retry(task, [failure.id]).then((done) => done && onDealt())}
      />
      <IconButton
        icon={X}
        size={15}
        label={t("transfers.skipName", { name })}
        onClick={() => void skip(task, [failure.id]).then((done) => done && onDealt())}
      />
    </li>
  );
}

/** The host sends no other operations to another place. */
const MOVABLE: ReadonlySet<OperationKind> = new Set<OperationKind>([
  "copy",
  "move",
  "compress",
  "extract",
]);

/** Why an operation stopped by itself, below it. Nothing when a person paused it. */
export function Interruption({ status }: { status: OperationStatus }) {
  const { t, bytes } = useText();
  const reason = status.state === "paused" ? status.paused : null;
  const place = useFolderLabel(reason && reason.kind !== "user" ? reason.path : "");
  const { task } = status;
  if (!reason || reason.kind === "user") return null;
  const resume = (label: string, icon: Icon) => (
    <Button variant="primary" icon={icon} onClick={() => void resumeTask(task)}>
      {t(label)}
    </Button>
  );
  if (reason.kind === "connectionLost") {
    return (
      <Note
        tone="warning"
        icon={CloudSlash}
        title={t("transfers.connectionLost", { place })}
        action={resume("transfers.tryNow", ArrowClockwise)}
      />
    );
  }
  if (reason.kind === "driveRemoved") {
    return (
      <Note
        tone="warning"
        title={t("transfers.driveRemoved", { place })}
        action={resume("transfers.goOn", Play)}
      />
    );
  }
  const values = { place, size: bytes(reason.missingBytes) };
  const mayMove = !status.hasChanges && status.step === "do" && MOVABLE.has(status.operation.kind);
  return !mayMove ? (
    <Note
      tone="warning"
      title={t("transfers.diskFull", values)}
      action={resume("transfers.goOn", Play)}
    />
  ) : (
    <Note
      tone="warning"
      title={t("transfers.diskFullElsewhere", values)}
      action={
        <>
          <Button onClick={() => void resumeTask(task)}>{t("transfers.goOn")}</Button>
          <Button variant="primary" icon={FolderOpen} onClick={() => void changeTarget(task)}>
            {t("transfers.changeTarget")}
          </Button>
        </>
      }
    />
  );
}
