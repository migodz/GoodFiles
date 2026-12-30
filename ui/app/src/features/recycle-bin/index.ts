import { ArrowUUpLeft, CheckSquare, FolderSimple, Trash, X } from "@phosphor-icons/react";
import { defineFeature } from "../../core/feature";
import { activeTab, placeOf, useNavigation } from "../../core/navigation";
import { emptyBin, purgeSelected } from "./purge";
import { RecyclePage } from "./recycle-page";
import {
  clearSelection,
  restoreAll,
  restoreSelected,
  restoreTo,
  selectAll,
  usageOf,
  useBin,
} from "./store";

const isOpen = () => placeOf(activeTab()).kind === "recycleBin";
const hasSelection = () => isOpen() && useBin.getState().selection.size > 0;
const watch = [useBin, useNavigation];

export default defineFeature({
  id: "recycle-bin",
  pages: { recycleBin: RecyclePage },
  commands: [
    {
      id: "recycle-bin.restore",
      icon: ArrowUUpLeft,
      watch,
      enabled: hasSelection,
      run: restoreSelected,
    },
    {
      id: "recycle-bin.restoreTo",
      icon: FolderSimple,
      watch,
      enabled: hasSelection,
      run: restoreTo,
    },
    {
      id: "recycle-bin.restoreAll",
      icon: ArrowUUpLeft,
      watch,
      enabled: () => isOpen() && usageOf(useBin.getState()).items > 0,
      run: restoreAll,
    },
    {
      id: "recycle-bin.deletePermanently",
      icon: Trash,
      shortcuts: ["Delete", "Shift+Delete"],
      watch,
      enabled: hasSelection,
      run: purgeSelected,
    },
    {
      id: "recycle-bin.empty",
      icon: Trash,
      watch,
      enabled: () => isOpen() && usageOf(useBin.getState()).items > 0,
      run: emptyBin,
    },
    {
      id: "recycle-bin.selectAll",
      icon: CheckSquare,
      shortcuts: ["Ctrl+A"],
      watch,
      enabled: () => isOpen() && useBin.getState().items.length > 0,
      run: selectAll,
    },
    {
      id: "recycle-bin.clearSelection",
      icon: X,
      shortcuts: ["Esc"],
      watch,
      enabled: hasSelection,
      run: clearSelection,
    },
  ],
});
