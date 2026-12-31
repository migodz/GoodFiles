import { FileGlyph, IconButton } from "@goodfiles/kit";
import { X } from "@phosphor-icons/react";
import { useId, useRef } from "react";
import { useText } from "../../core/environment";
import css from "./excluded-folders.module.css";
import { FolderPath } from "./folder-path";
import { excludeFolder, includeFolder, useIndexStatus } from "./index-status";
import { useItemCount } from "./item-count";
import { isWithin } from "./paths";
import { focusFolder, focusNext, PickFolder } from "./pick-folder";
import { SettingsGroup } from "./rows";

export function ExcludedFolders() {
  const { t } = useText();
  const { status, unavailable } = useIndexStatus();
  const list = useRef<HTMLDivElement>(null);
  const add = (path: string) => {
    const known = useIndexStatus.getState().status?.excluded ?? [];
    const around = known.find((folder) => isWithin(path, folder));
    if (around === undefined) void excludeFolder(path);
    else focusFolder(list.current, around);
  };
  const remove = (path: string) => {
    focusNext(list.current, path);
    void includeFolder(path);
  };
  return (
    <SettingsGroup
      title="settings.privacy.excluded.title"
      description="settings.privacy.excluded.description"
    >
      <div ref={list}>
        {status?.excluded.map((path) => (
          <Folder key={path} path={path} onRemove={remove} />
        ))}
        <PickFolder
          label={t("settings.privacy.excluded.add")}
          reason={unavailable ? t(unavailable) : undefined}
          className={css.add}
          onPick={add}
        />
      </div>
    </SettingsGroup>
  );
}

function Folder({ path, onRemove }: { path: string; onRemove: (path: string) => void }) {
  const { t } = useText();
  const id = useId();
  const counted = useItemCount(path);
  const missing = counted === "missing";
  return (
    <div className={css.folder} data-folder={path} data-missing={missing || undefined}>
      <FileGlyph kind="folder" size={20} />
      <FolderPath path={path} id={id} />
      {counted && (
        <span id={`${id}-count`} className={css.count}>
          {missing
            ? t("settings.privacy.excluded.missing")
            : t("settings.items", { count: counted.items })}
        </span>
      )}
      <IconButton
        icon={X}
        size={14}
        label={t("settings.privacy.excluded.remove")}
        describedBy={missing ? `${id} ${id}-count` : id}
        onClick={() => onRemove(path)}
      />
    </div>
  );
}
