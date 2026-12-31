import { defineFeature } from "../../core/feature";
import { later, laterRun } from "../../core/later";
import { activeTab, placeOf, useNavigation } from "../../core/navigation";
import { useTasks } from "../operations/tasks";
import { clearSelection, isReturning, selectAll, usageOf, useBin } from "./state";

const RecyclePage = later(() => import("./recycle-page").then((m) => m.RecyclePage));
const restoring = () => import("./restore");
const purging = () => import("./purge");

const isOpen = () => placeOf(activeTab()).kind === "recycleBin";
const hasSelection = () => isOpen() && useBin.getState().selection.size > 0;
const canRestoreAll = () => {
  const { restoring, ...bin } = useBin.getState();
  return isOpen() && !restoring && usageOf(bin).items > 0;
};
const watch = [useBin, useNavigation];

export default defineFeature({
  id: "recycle-bin",
  pages: { recycleBin: RecyclePage },
  icons: () => import("./icons").then((m) => m.icons),
  commands: [
    {
      id: "recycle-bin.restore",
      watch,
      enabled: hasSelection,
      run: laterRun(() => restoring().then((m) => m.restoreSelected)),
    },
    {
      id: "recycle-bin.restoreTo",
      watch,
      enabled: hasSelection,
      run: laterRun(() => restoring().then((m) => m.restoreTo)),
    },
    {
      id: "recycle-bin.restoreAll",
      watch,
      enabled: canRestoreAll,
      run: laterRun(() => restoring().then((m) => m.restoreAll)),
    },
    {
      id: "recycle-bin.deletePermanently",
      shortcuts: ["Delete", "Ctrl+D", "Shift+Delete"],
      watch,
      enabled: hasSelection,
      run: laterRun(() => purging().then((m) => m.purgeSelected)),
    },
    {
      id: "recycle-bin.empty",
      watch: [...watch, useTasks],
      enabled: () => canRestoreAll() && !isReturning(),
      run: laterRun(() => purging().then((m) => m.emptyBin)),
    },
    {
      id: "recycle-bin.properties",
      shortcuts: ["Alt+Enter"],
      watch,
      enabled: hasSelection,
      run: laterRun(() => restoring().then((m) => m.openSelected)),
    },
    {
      id: "recycle-bin.selectAll",
      shortcuts: ["Ctrl+A"],
      watch,
      enabled: () => isOpen() && useBin.getState().items.length > 0,
      run: selectAll,
    },
    {
      id: "recycle-bin.clearSelection",
      shortcuts: ["Esc"],
      watch,
      enabled: hasSelection,
      run: clearSelection,
    },
  ],
});
