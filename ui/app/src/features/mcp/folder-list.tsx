import { FileGlyph, IconButton, ScrollArea } from "@goodfiles/kit";
import { X } from "@phosphor-icons/react";
import { useId, useLayoutEffect, useRef, useState } from "react";
import { call } from "../../core/bridge";
import { useText } from "../../core/environment";
import { FolderPath } from "../settings/folder-path";
import { isWithin } from "../settings/paths";
import { focusFolder, focusNext, PickFolder } from "../settings/pick-folder";
import css from "./folder-list.module.css";

interface Props {
  folders: readonly string[];
  /** Gets a function, because the folders may have changed while Windows showed its window. */
  onChange: (change: (folders: readonly string[]) => readonly string[]) => void;
  /** The last folder that was chosen is excluded from the search, and so was not added. */
  refused: boolean;
  onRefused: (refused: boolean) => void;
}

/** The host checks this as well, and knows more about links. Here it can be said at once. */
async function isExcluded(path: string): Promise<boolean> {
  try {
    const { excluded } = await call("search.indexStatus");
    return excluded.some((folder) => isWithin(path, folder));
  } catch {
    return false;
  }
}

/** The folders that an application may use, for a dialog. */
export function FolderList({ folders, onChange, refused, onRefused }: Props) {
  const { t } = useText();
  const list = useRef<HTMLDivElement>(null);
  const scroller = useRef<HTMLDivElement>(null);
  const [added, setAdded] = useState<string | null>(null);
  useLayoutEffect(() => {
    if (added !== null) scroller.current?.scrollTo(0, scroller.current.scrollHeight);
  }, [added]);
  const add = async (path: string) => {
    onRefused(false);
    const around = folders.find((folder) => isWithin(path, folder));
    if (around !== undefined) {
      focusFolder(list.current, around);
      return;
    }
    if (await isExcluded(path)) {
      onRefused(true);
      return;
    }
    onChange((now) => (now.some((folder) => isWithin(path, folder)) ? now : [...now, path]));
    setAdded(path);
  };
  const remove = (path: string) => {
    focusNext(list.current, path);
    onRefused(false);
    onChange((now) => now.filter((folder) => folder !== path));
    setAdded(null);
  };
  return (
    <div ref={list}>
      <div className={css.folders}>
        <ScrollArea scroller={scroller} className={css.scroller}>
          {folders.map((path) => (
            <Folder key={path} path={path} onRemove={remove} />
          ))}
        </ScrollArea>
      </div>
      <PickFolder
        label={t("mcp.addFolder")}
        className={css.add}
        onPick={(path) => void add(path)}
      />
      {refused && (
        <p role="alert" className={css.refused}>
          {t("mcp.folderExcluded")}
        </p>
      )}
    </div>
  );
}

function Folder({ path, onRemove }: { path: string; onRemove: (path: string) => void }) {
  const { t } = useText();
  const id = useId();
  return (
    <div className={css.folder} data-folder={path}>
      <FileGlyph kind="folder" size={20} />
      <FolderPath path={path} id={id} />
      <IconButton
        icon={X}
        size={14}
        label={t("mcp.removeFolder")}
        describedBy={id}
        onClick={() => onRemove(path)}
      />
    </div>
  );
}
