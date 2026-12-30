import type { Version } from "@goodfiles/contracts";
import { Button, IconButton, ProgressBar } from "@goodfiles/kit";
import { ArrowSquareOut, CheckCircle, ClockCounterClockwise } from "@phosphor-icons/react";
import { useEffect, useState } from "react";
import { call } from "../../core/bridge";
import { useText } from "../../core/environment";
import { cancelTask, useTasks } from "../operations/tasks";
import { restore, useRestoring } from "./restore";
import { useMoment, Waiting } from "./rows";
import type { Subject } from "./store";
import css from "./versions-tab.module.css";

interface Props {
  subject: Subject;
  fixed: string | undefined;
  onError: (error: unknown) => void;
}

export function VersionsTab({ subject, fixed, onError }: Props) {
  const { t, bytes } = useText();
  const moment = useMoment();
  const [versions, setVersions] = useState<readonly Version[]>();
  const [failed, setFailed] = useState(false);
  const task = useRestoring(({ tasks }) => tasks.get(subject.path));
  const done = useRestoring((state) => (state.done?.subject === subject ? state.done : null));
  const fraction = useTasks(({ tasks }) => tasks.get(task ?? -1)?.progress.fraction ?? null);
  const running = task !== undefined;
  useEffect(() => {
    let wanted = true;
    const [item] = subject.items;
    if (!item) return;
    call("shell.versions", { item }).then(
      (found) => wanted && setVersions(found.versions),
      (error: unknown) => {
        if (!wanted) return;
        setFailed(true);
        onError(error);
      },
    );
    return () => {
      wanted = false;
    };
  }, [subject, onError]);

  const open = ({ path }: Version) =>
    call("shell.open", { items: [{ kind: "path", path }], app: null }).catch(onError);
  // The reason stands below.
  if (failed) return null;
  if (!versions) {
    return (
      <div className={css.waiting}>
        <Waiting />
      </div>
    );
  }
  if (versions.length === 0) return <p className={css.empty}>{t("properties.versionsEmpty")}</p>;
  return (
    <>
      <ul className={css.list}>
        {versions.map((version) => (
          <li key={version.path}>
            <span className={css.time}>{moment(version.takenMs)}</span>
            <span className={css.size}>{version.size !== null && bytes(version.size)}</span>
            <IconButton
              icon={ArrowSquareOut}
              size={16}
              label={t("properties.versionOpen")}
              onClick={() => void open(version)}
            />
            <IconButton
              icon={ClockCounterClockwise}
              size={16}
              label={t("properties.versionRestore")}
              disabled={fixed !== undefined || running}
              {...(fixed !== undefined && { reason: fixed })}
              onClick={() => void restore(subject, version, moment(version.takenMs))}
            />
          </li>
        ))}
      </ul>
      {running && (
        <div className={css.running}>
          <ProgressBar value={fraction} label={t("properties.restoring")} />
          {task !== null && (
            <Button size="compact" onClick={() => void cancelTask(task)}>
              {t("properties.stop")}
            </Button>
          )}
        </div>
      )}
      <p className={css.done} role="status">
        {done && (
          <>
            <CheckCircle size={16} aria-hidden />
            {t("properties.restored", {
              time: moment(versions.find(({ path }) => path === done.version)?.takenMs ?? 0),
            })}
          </>
        )}
      </p>
    </>
  );
}
