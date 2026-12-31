import { Button, Dialog } from "@goodfiles/kit";
import { useState } from "react";
import { useText } from "../../core/environment";
import { useFolderAccess } from "./folder-access";
import css from "./folder-access-dialog.module.css";
import { FolderList } from "./folder-list";

/** Changes the folders of an application that is connected already. */
export function FolderAccessDialog() {
  const { t } = useText();
  const asked = useFolderAccess((state) => state.asked);
  const [last, setLast] = useState(asked);
  const [folders, setFolders] = useState<readonly string[]>([]);
  const [refused, setRefused] = useState(false);
  if (asked && asked !== last) {
    setLast(asked);
    setFolders(asked.client.folders);
    setRefused(false);
  }
  if (!last) return null;
  const { client, answer } = last;
  const missing = folders.length === 0 && client.access !== "disabled";
  const save = () => {
    if (missing) return;
    const same =
      folders.length === client.folders.length &&
      folders.every((folder, at) => folder === client.folders[at]);
    // A change withdraws the requests of the application, so there is none without a reason.
    answer(same ? null : [...folders]);
  };
  return (
    <Dialog
      open={asked !== null}
      title={t("mcp.folders")}
      width={500}
      onClose={() => answer(null)}
      footer={
        <>
          <Button size="large" onClick={() => answer(null)}>
            {t("common.cancel")}
          </Button>
          <Button
            size="large"
            variant="primary"
            data-initial-focus={!missing || undefined}
            disabled={missing}
            reason={missing ? t("mcp.unavailable.noFolder") : undefined}
            onClick={save}
          >
            {t("common.save")}
          </Button>
        </>
      }
    >
      <div className={css.folders}>
        <FolderList
          folders={folders}
          onChange={setFolders}
          refused={refused}
          onRefused={setRefused}
        />
      </div>
    </Dialog>
  );
}
