import type { FileKind, NewFileType } from "@goodfiles/contracts";
import { Button, FileGlyph, MenuButton, type MenuEntry } from "@goodfiles/kit";
import { Plus } from "@phosphor-icons/react";
import { useEffect } from "react";
import { create } from "zustand";
import { call } from "../../core/bridge";
import { commandEntry } from "../../core/command-items";
import { useCommandEnabled } from "../../core/commands";
import { useText } from "../../core/environment";
import { placeOf, useActiveTab } from "../../core/navigation";
import { showError } from "../../core/notice";
import { useFolder } from "../folder/store";
import { newFile } from "./actions";
import { canWrite } from "./selected";

/** Those that people look for first, under a name of our own. */
const OFFICE: Record<string, [label: string, kind: FileKind]> = {
  ".docx": ["operations.kindWord", "document"],
  ".xlsx": ["operations.kindExcel", "spreadsheet"],
  ".pptx": ["operations.kindPowerPoint", "presentation"],
};
/** Always there, whatever is installed. */
const OWN = new Set([".txt", ".md"]);

/** Read once: which ones there are changes only with the installed apps. */
const useFileTypes = create<{ types: readonly NewFileType[] }>(() => ({ types: [] }));
let asked = false;

function askForFileTypes(): void {
  if (asked) return;
  asked = true;
  call("shell.newFileTypes").then(
    (found) => useFileTypes.setState(found),
    // The menu still has what does not depend on other apps.
    () => {
      asked = false;
    },
  );
}

/** What can be made in the folder on screen. */
export function useNewEntries(): MenuEntry[] {
  const { t, locale } = useText();
  const file = (id: string, kind: FileKind) =>
    commandEntry(id, t, {
      label: t(id.replace("operations.new", "operations.kind")),
      icon: <FileGlyph kind={kind} size={19} />,
    });
  const types = useFileTypes((state) => state.types);
  useEffect(askForFileTypes, []);
  const order = Object.keys(OFFICE);
  const known = types.filter(({ extension }) => extension in OFFICE);
  const others = types.filter(({ extension }) => !OWN.has(extension) && !(extension in OFFICE));
  known.sort((a, b) => order.indexOf(a.extension) - order.indexOf(b.extension));
  others.sort((a, b) => a.label.localeCompare(b.label, locale));
  const typed = [...known, ...others].map(({ extension, label, icon, template }) => {
    const [own, kind] = OFFICE[extension] ?? [null, "other" as const];
    const name = own ? t(own) : label;
    return {
      id: extension,
      label: name,
      icon:
        icon && !own ? (
          <img src={icon} width={16} height={16} alt="" />
        ) : (
          <FileGlyph kind={kind} size={19} />
        ),
      disabled: !canWrite(),
      onSelect: () => {
        const type = t("operations.newFileName", { type: name });
        newFile(`${type}${extension}`, template).catch(showError);
      },
    };
  });
  return [
    commandEntry("operations.newFolder", t, { label: t("operations.kindFolder") }),
    "divider",
    file("operations.newText", "text"),
    file("operations.newMarkdown", "text"),
    ...typed,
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
