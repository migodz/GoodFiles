import { Check, CursorText, X } from "@phosphor-icons/react";
import { defineFeature } from "../../core/feature";
import { canWrite, countSelected, selectedEntries, watch } from "../operations/selected";
import { openBatchRename, useShown } from "./batch-rename";
import type { RenameItem } from "./session";

const isShown = () => useShown.getState().page !== null;

const selectedItems = (): RenameItem[] =>
  selectedEntries().map(({ path, name, kind, modifiedMs }) => ({
    // The numbers of the entries end with the list, which the new page replaces.
    item: { kind: "path", path },
    path,
    name,
    kind,
    modifiedMs: modifiedMs ?? 0,
  }));

export default defineFeature({
  id: "rename",
  commands: [
    {
      id: "rename.open",
      icon: CursorText,
      shortcuts: ["F2"],
      watch: [...watch, useShown],
      enabled: () => !isShown() && canWrite() && countSelected() > 1,
      run: () => openBatchRename(selectedItems()),
    },
    {
      id: "rename.apply",
      icon: Check,
      shortcuts: ["Ctrl+Enter"],
      watch: [useShown],
      enabled: isShown,
      run: () => useShown.getState().page?.apply(),
    },
    {
      id: "rename.close",
      icon: X,
      shortcuts: ["Esc"],
      watch: [useShown],
      enabled: isShown,
      run: () => useShown.getState().page?.close(),
    },
  ],
});
