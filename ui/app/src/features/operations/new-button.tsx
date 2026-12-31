import { Button, Opener } from "@goodfiles/kit";
import { Plus } from "@phosphor-icons/react";
import { useCommandEnabled } from "../../core/commands";
import { useText } from "../../core/environment";
import { later } from "../../core/later";
import { placeOf, useActiveTab } from "../../core/navigation";
import { useFolder } from "../folder/store";

const NewMenu = later(() => import("./new-menu").then((m) => m.NewMenu));

/** Beside the path, until the page of a folder has a bar for its views. */
export function NewButton() {
  const { t } = useText();
  const isFolder = placeOf(useActiveTab()).kind === "folder";
  const opened = useFolder((state) => state.opened !== null);
  const canCreate = useCommandEnabled("operations.newFolder");
  if (!isFolder) return null;
  return (
    <Opener kind="menu" content={(opened) => <NewMenu {...opened} />}>
      {(trigger) => (
        <Button
          variant="primary"
          icon={Plus}
          disabled={!canCreate}
          reason={opened ? t("operations.readOnly") : undefined}
          {...trigger}
        >
          {t("operations.new")}
        </Button>
      )}
    </Opener>
  );
}
