import type { TaskId } from "@goodfiles/contracts";
import { Banner, Button, IconButton, ProgressBar, TagLabel, TextField } from "@goodfiles/kit";
import { PencilSimple, WarningCircle, X } from "@phosphor-icons/react";
import { useCallback, useEffect, useId, useState } from "react";
import { call, HostError } from "../../core/bridge";
import { useText } from "../../core/environment";
import { useTags } from "../../core/tags";
import { ask } from "../operations/ask";
import { moment } from "../operations/attention";
import { ConfirmDialog } from "../operations/confirm-dialog";
import { Dialog } from "../operations/dialog";
import { MiddleName } from "../operations/middle-name";
import { useNameReason } from "../operations/name-reason";
import { extensionStart } from "../operations/names";
import { Paper } from "../operations/pictures";
import { shortName } from "../operations/short-name";
import { type Task, useTasks } from "../operations/tasks";
import { useTypeName } from "../operations/type-name";
import { clearChecksums } from "./checksums";
import { ChecksumsTab } from "./checksums-tab";
import { GeneralTab } from "./general-tab";
import { PermissionsTab } from "./permissions-tab";
import css from "./properties-dialog.module.css";
import {
  change,
  changesDetails,
  closeProperties,
  isDirty,
  problemOfName,
  type Subject,
  save,
  showTab,
  stopSaving,
  type Tab,
  useProperties,
} from "./store";
import { Tabs } from "./tabs";
import { VersionsTab } from "./versions-tab";

export function PropertiesDialog() {
  const subject = useProperties((state) => state.subject);
  const session = useProperties((state) => state.session);
  return subject && <Opened key={session} subject={subject} />;
}

const setError = (error: unknown) => {
  const reason = error instanceof HostError ? error : new HostError({ code: "internal" });
  if (reason.info.code !== "cancelled") useProperties.setState({ error: reason, elevate: null });
};

function Opened({ subject }: { subject: Subject }) {
  const { t } = useText();
  const { open, tab, saving, task, parts, error, failedFiles, elevate } = useProperties();
  const isFinal = useProperties(changesDetails);
  const panel = useId();
  const several = subject.count > 1;
  const fixed = subject.canWrite
    ? undefined
    : t(subject.inBin ? "properties.inRecycleBin" : "properties.placeIsReadOnly");
  useEffect(() => (open ? clearChecksums : undefined), [open]);

  const close = useCallback(async () => {
    const state = useProperties.getState();
    if (state.saving) return;
    if (
      !isDirty(state) ||
      (await ask((asking) => <Discard asking={asking} subject={subject} />, moment()))
    ) {
      closeProperties();
    }
  }, [subject]);

  const label = (value: Tab, name: string) => ({ value, label: t(`properties.tab${name}`) });
  const tabs = [
    label("general", "General"),
    label("permissions", "Permissions"),
    ...(several || subject.inBin ? [] : [label("versions", "Versions")]),
    // The host reads nothing in the recycle bin.
    ...(several || subject.hasFolder || subject.inBin ? [] : [label("checksums", "Checksums")]),
  ];
  const code = error?.info.code;
  const reason = t(
    code === "noRecycleBin" ? "properties.versionRestoreUnavailable" : `error.${code}`,
  );
  const notSaved = t("properties.filesNotSaved", {
    count: failedFiles,
    name: shortName(error?.info.path?.split("\\").at(-1) ?? ""),
  });
  return (
    <Dialog
      open={open}
      title={several ? t("properties.multiTitle", { count: subject.count }) : t("properties.title")}
      width={560}
      height={630}
      dismissable
      onClose={() => void close()}
      onSubmit={() => void save()}
      header={
        <>
          <Header subject={subject} fixed={fixed} onClose={() => void close()} />
          <Tabs tabs={tabs} value={tab} onChange={showTab} panel={panel} />
        </>
      }
      notice={
        error && (
          <div className={css.notice}>
            <Banner
              icon={WarningCircle}
              tone="danger"
              inside
              alert
              title={failedFiles > 0 && several ? notSaved : reason}
              actions={
                elevate && (
                  <Button size="compact" onClick={() => void elevate()}>
                    {t("operations.retryElevated")}
                  </Button>
                )
              }
            >
              {failedFiles > 0 && several && reason}
            </Banner>
          </div>
        )
      }
      note={
        task !== null ? (
          <Saving task={task} />
        ) : parts ? (
          <Stoppable fraction={parts.done / parts.total} />
        ) : (
          isFinal && <span className={css.final}>{t("properties.detailsNotUndone")}</span>
        )
      }
      footer={
        <>
          <Button size="large" disabled={saving} onClick={() => void close()}>
            {t("operations.cancel")}
          </Button>
          <Button size="large" variant="primary" type="submit" disabled={saving}>
            {t("properties.save")}
          </Button>
        </>
      }
    >
      <div role="tabpanel" id={panel} aria-labelledby={`${panel}-${tab}`} className={css.panel}>
        {tab === "general" && <GeneralTab subject={subject} fixed={fixed} onError={setError} />}
        {tab === "permissions" && <PermissionsTab subject={subject} onError={setError} />}
        {tab === "versions" && <VersionsTab subject={subject} fixed={fixed} onError={setError} />}
        {tab === "checksums" && <ChecksumsTab subject={subject} onError={setError} />}
      </div>
    </Dialog>
  );
}

/** Changing everything in a folder takes a while, and can be stopped. */
function Saving({ task }: { task: TaskId }) {
  return <Stoppable fraction={useTasks(({ tasks }) => fractionOf(tasks.get(task)))} />;
}

const fractionOf = (task: Task | undefined) => task?.progress.fraction ?? null;

function Stoppable({ fraction }: { fraction: number | null }) {
  const { t } = useText();
  return (
    <div className={css.saving}>
      <ProgressBar value={fraction} label={t("properties.saving")} />
      <Button size="compact" onClick={stopSaving}>
        {t("properties.stop")}
      </Button>
    </div>
  );
}

function Discard({
  asking,
  subject,
}: {
  asking: Parameters<Parameters<typeof ask>[0]>[0];
  subject: Subject;
}) {
  const { t } = useText();
  return (
    <ConfirmDialog
      asking={asking}
      title={t("properties.discardTitle")}
      {...(subject.count === 1 && {
        description: t("properties.discardDescription", { name: shortName(subject.name) }),
      })}
      confirm={t("properties.discardConfirm")}
      careful
    />
  );
}

interface HeaderProps {
  subject: Subject;
  fixed: string | undefined;
  onClose: () => void;
}

function Header({ subject, fixed, onClose }: HeaderProps) {
  const { t } = useText();
  const { nameOf } = useTypeName();
  const [item] = subject.items;
  const several = subject.count > 1;
  return (
    <header className={css.header}>
      <div className={css.picture}>
        {item && (
          <Paper
            of={{ item, id: subject.path, kind: subject.kind, modifiedMs: subject.modifiedMs }}
            width={96}
            height={64}
            glyph={48}
          />
        )}
      </div>
      <div className={css.about}>
        {several ? (
          <h2>{t("properties.multiTitle", { count: subject.count })}</h2>
        ) : (
          <Name subject={subject} fixed={fixed} />
        )}
        {!several && (
          <div className={css.type}>
            <Tags path={subject.path} />
            <span>{nameOf(subject.name, subject.kind)}</span>
          </div>
        )}
      </div>
      <IconButton icon={X} size={16} label={t("properties.close")} onClick={onClose} />
    </header>
  );
}

function Name({ subject, fixed }: Omit<HeaderProps, "onClose">) {
  const { t } = useText();
  const reasonOf = useNameReason();
  const [editing, setEditing] = useState(false);
  const { name } = useProperties((state) => state.now);
  const old = useProperties((state) => state.before.name);
  const problem = useProperties((state) => problemOfName(state.now.name, state));
  const isFolder = subject.kind === "folder";
  // The root of a drive has no name of its own.
  const isRoot = subject.path === subject.folder;
  if (!editing) {
    return (
      <div className={css.name}>
        <h2>
          <MiddleName name={name} />
        </h2>
        {!isRoot && (
          <IconButton
            icon={PencilSimple}
            size={16}
            label={t("properties.rename")}
            disabled={fixed !== undefined}
            {...(fixed !== undefined && { reason: fixed })}
            onClick={() => setEditing(true)}
          />
        )}
      </div>
    );
  }
  return (
    <div className={css.editing}>
      <TextField
        ref={(field) => {
          if (!field || field.dataset.ready) return;
          field.dataset.ready = "true";
          field.focus();
          field.setSelectionRange(0, extensionStart(name, isFolder));
        }}
        hideLabel
        size="compact"
        label={t("properties.name")}
        value={name}
        {...(problem && { error: reasonOf(problem, name) })}
        onChange={(text) => change({ name: text })}
        onKeyDown={(event) => {
          if (event.key !== "Escape" || event.nativeEvent.isComposing) return;
          // Gives up the name alone, not the dialog.
          event.preventDefault();
          event.stopPropagation();
          change({ name: old });
          setEditing(false);
        }}
      />
    </div>
  );
}

function Tags({ path }: { path: string }) {
  const all = useTags((state) => state.tags);
  const [own, setOwn] = useState<readonly string[]>([]);
  useEffect(() => {
    let wanted = true;
    call("library.records", { paths: [path] }).then(
      ({ items }) => wanted && setOwn(items[0]?.tags ?? []),
      // They are an addition here, and have a page of their own.
      () => undefined,
    );
    return () => {
      wanted = false;
    };
  }, [path]);
  const tags = all.filter(({ id }) => own.includes(id));
  return tags.slice(0, 3).map(({ id, name, color }) => (
    <TagLabel key={id} color={color}>
      {name}
    </TagLabel>
  ));
}
