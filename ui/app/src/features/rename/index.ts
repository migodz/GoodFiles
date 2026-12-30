import { Check, CursorText, X } from "@phosphor-icons/react";
import { defineFeature } from "../../core/feature";
import { activeTab, placeOf } from "../../core/navigation";
import { canWrite, countSelected, selectedItems, watch } from "../operations/selected";
import { openBatchRename, useShown } from "./batch-rename";
import type { RenameItem } from "./session";

const isShown = () => useShown.getState().page !== null;

async function openForSelected(): Promise<void> {
  const place = placeOf(activeTab());
  const items = (await selectedItems()).map(
    ({ path, name, kind, modifiedMs }): RenameItem => ({
      // The numbers of the entries end with the list, which the new page replaces.
      item: { kind: "path", path },
      path,
      name,
      kind,
      modifiedMs,
    }),
  );
  if (items.length > 0 && placeOf(activeTab()) === place && !isShown()) openBatchRename(items);
}

export default defineFeature({
  id: "rename",
  commands: [
    {
      id: "rename.open",
      icon: CursorText,
      within: "noText",
      shortcuts: ["F2"],
      watch: [...watch, useShown],
      enabled: () => !isShown() && canWrite() && countSelected() > 1,
      run: openForSelected,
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
