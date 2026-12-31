// The menu with what can be made in a folder.
import type { FileKind, NewFileType } from "@goodfiles/contracts";
import { FileGlyph, Menu, type MenuEntry } from "@goodfiles/kit";
import { type ComponentProps, useEffect } from "react";
import { create } from "zustand";
import { call } from "../../core/bridge";
import { commandEntry } from "../../core/command-items";
import { useText } from "../../core/environment";
import { showError } from "../../core/notice";
import { newFile } from "./actions";
import { canWrite, chosen } from "./selected";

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

type MenuProps = Omit<ComponentProps<typeof Menu>, "label" | "entries" | "align">;

export function NewMenu(props: MenuProps) {
  const { t } = useText();
  return <Menu label={t("operations.new")} align="end" entries={useNewEntries()} {...props} />;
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
        newFile(chosen(), `${type}${extension}`, template).catch(showError);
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
