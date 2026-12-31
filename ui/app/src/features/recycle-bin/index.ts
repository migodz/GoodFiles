import { defineFeature } from "../../core/feature";
import { later, laterIcons, laterRun } from "../../core/later";
import { activeTab, placeOf, useNavigation } from "../../core/navigation";
import { moment } from "../operations/attention";
import { useTasks } from "../operations/tasks";
import {
  clearSelection,
  isReturning,
  type OfDrive,
  type Selected,
  selectAll,
  selectedOf,
  usageOf,
  useBin,
} from "./state";

const icon = laterIcons(() => import("./icons"));

const RecyclePage = later(() => import("./recycle-page").then((m) => m.RecyclePage));
const restoring = () => import("./restore");
const purging = () => import("./purge");

const isOpen = () => placeOf(activeTab()).kind === "recycleBin";
const hasSelection = () => isOpen() && useBin.getState().selection.size > 0;
const canRestoreAll = () => {
  const { restoring, ...bin } = useBin.getState();
  return isOpen() && !restoring && usageOf(bin).items > 0;
};
/** What a command works on, taken when it starts. */
const selected = () => ({ items: selectedOf(useBin.getState()), since: moment() });
const ofDrive = () => ({ drive: useBin.getState().drive, since: moment() });
const watch = [useBin, useNavigation];

export default defineFeature({
  id: "recycle-bin",
  pages: { recycleBin: RecyclePage },
  commands: [
    {
      id: "recycle-bin.restore",
      icon: icon("ArrowUUpLeft"),
      watch,
      enabled: hasSelection,
      run: laterRun<Selected>(() => restoring().then((m) => m.restoreSelected), selected),
    },
    {
      id: "recycle-bin.restoreTo",
      icon: icon("FolderSimple"),
      watch,
      enabled: hasSelection,
      run: laterRun<Selected>(() => restoring().then((m) => m.restoreTo), selected),
    },
    {
      id: "recycle-bin.restoreAll",
      icon: icon("ArrowUUpLeft"),
      watch,
      enabled: canRestoreAll,
      run: laterRun<OfDrive>(() => restoring().then((m) => m.restoreAll), ofDrive),
    },
    {
      id: "recycle-bin.deletePermanently",
      icon: icon("Trash"),
      shortcuts: ["Delete", "Ctrl+D", "Shift+Delete"],
      watch,
      enabled: hasSelection,
      run: laterRun<Selected>(() => purging().then((m) => m.purgeSelected), selected),
    },
    {
      id: "recycle-bin.empty",
      icon: icon("Trash"),
      watch: [...watch, useTasks],
      enabled: () => canRestoreAll() && !isReturning(),
      run: laterRun<OfDrive>(() => purging().then((m) => m.emptyBin), ofDrive),
    },
    {
      id: "recycle-bin.properties",
      icon: icon("Info"),
      shortcuts: ["Alt+Enter"],
      watch,
      enabled: hasSelection,
      run: laterRun<Selected>(() => restoring().then((m) => m.openSelected), selected),
    },
    {
      id: "recycle-bin.selectAll",
      icon: icon("CheckSquare"),
      shortcuts: ["Ctrl+A"],
      watch,
      enabled: () => isOpen() && useBin.getState().items.length > 0,
      run: selectAll,
    },
    {
      id: "recycle-bin.clearSelection",
      icon: icon("X"),
      shortcuts: ["Esc"],
      watch,
      enabled: hasSelection,
      run: clearSelection,
    },
  ],
});
