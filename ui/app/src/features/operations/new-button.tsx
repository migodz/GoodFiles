import type { FileKind } from "@goodfiles/contracts";
import { Button, FileGlyph, MenuButton, type MenuEntry } from "@goodfiles/kit";
import { Plus } from "@phosphor-icons/react";
import { commandEntry } from "../../core/command-items";
import { useCommandEnabled } from "../../core/commands";
import { useText } from "../../core/environment";
import { placeOf, useActiveTab } from "../../core/navigation";
import { useFolder } from "../folder/store";

/** What can be made in the folder on screen. */
export function useNewEntries(): MenuEntry[] {
  const { t } = useText();
  const file = (id: string, kind: FileKind) =>
    commandEntry(id, t, {
      label: t(id.replace("operations.new", "operations.kind")),
      icon: <FileGlyph kind={kind} size={19} />,
    });
  return [
    commandEntry("operations.newFolder", t, { label: t("operations.kindFolder") }),
    "divider",
    file("operations.newText", "text"),
    file("operations.newMarkdown", "text"),
    "divider",
    commandEntry("operations.newFromClipboard", t),
  ];
}

/** Beside the path, until the page of a folder has a bar for its views. */
export function NewButton() {
  const { t } = useText();
  const isFolder = placeOf(useActiveTab()).kind === "folder";
  const opened = useFolder((state) => state.opened !== null);
  const canCreate = useCommandEnabled("operations.newFolder");
  const entries = useNewEntries();
  if (!isFolder) return null;
  return (
    <MenuButton label={t("operations.new")} align="end" entries={entries}>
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
    </MenuButton>
  );
}
