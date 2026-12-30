import type { Version } from "@goodfiles/contracts";
import { IconButton } from "@goodfiles/kit";
import { ArrowSquareOut, ClockCounterClockwise } from "@phosphor-icons/react";
import { useEffect, useState } from "react";
import { call, HostError } from "../../core/bridge";
import { useEnvironment, useText } from "../../core/environment";
import { ask } from "../operations/ask";
import { ConfirmDialog, shortName } from "../operations/confirm-dialog";
import { attempt } from "../operations/perform";
import { useMoment, Waiting } from "./rows";
import { readAgain, type Subject } from "./store";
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
  useEffect(() => {
    let wanted = true;
    const [item] = subject.items;
    if (!item) return;
    call("shell.versions", { item }).then(
      (found) => wanted && setVersions(found.versions),
      (error: unknown) => {
        if (!wanted) return;
        setVersions([]);
        onError(error);
      },
    );
    return () => {
      wanted = false;
    };
  }, [subject, onError]);

  const open = ({ path }: Version) =>
    call("shell.open", { items: [{ kind: "path", path }], app: null }).catch(onError);
  if (!versions) {
    return (
      <div className={css.waiting}>
        <Waiting />
      </div>
    );
  }
  if (versions.length === 0) return <p className={css.empty}>{t("properties.versionsEmpty")}</p>;
  return (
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
          {canRestore(version) && (
            <IconButton
              icon={ClockCounterClockwise}
              size={16}
              label={t("properties.versionRestore")}
              disabled={fixed !== undefined}
              {...(fixed !== undefined && { reason: fixed })}
              onClick={() => void restore(subject, version, moment(version.takenMs)).catch(onError)}
            />
          )}
        </li>
      ))}
    </ul>
  );
}

/** A copy keeps the name of what it is made from, which file history has changed. */
const canRestore = ({ path, name }: Version) => path.endsWith(`\\${name}`);

async function restore(subject: Subject, { path }: Version, time: string): Promise<void> {
  const { t } = useEnvironment.getState().translator;
  const yes = await ask((asking) => (
    <ConfirmDialog
      asking={asking}
      title={t("properties.restoreTitle")}
      description={t("properties.restoreDescription", { name: shortName(subject.name), time })}
      confirm={t("properties.restoreConfirm")}
    />
  ));
  if (!yes) return;
  const { status } = await attempt({
    kind: "copy",
    items: [{ kind: "path", path }],
    target: subject.folder,
    options: { verify: false, onConflict: "replace" },
  });
  if (status.failures[0]) throw new HostError(status.failures[0].error);
  await readAgain();
}
