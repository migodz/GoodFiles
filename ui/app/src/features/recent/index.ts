import {
  ArrowClockwise,
  Clock,
  Eraser,
  FolderSimple,
  SelectionAll,
  SelectionSlash,
  X,
} from "@phosphor-icons/react";
import { defineFeature } from "../../core/feature";
import { activeTab, navigate, placeOf } from "../../core/navigation";
import { startParams } from "../../core/params";
import { lazyPart } from "../home/lazy-part";
import {
  askToClear,
  clearSelection,
  hasRecords,
  selectAll,
  selectedItems,
  useRecent,
} from "./state";

const page = lazyPart(async () => (await import("./page")).RecentPage);

const { getState } = useRecent;
const watch = [useRecent];
const hasSelection = () => getState().open && getState().selection.size > 0;
const selectedFile = () => {
  const [item, ...more] = hasSelection() ? selectedItems() : [];
  return item && more.length === 0 && !item.folder ? item : null;
};

export default defineFeature({
  id: "recent",
  pages: { recent: page.Part },
  commands: [
    {
      id: "recent.open",
      icon: Clock,
      run: () => navigate.to({ kind: "recent" }),
    },
    {
      id: "recent.refresh",
      icon: ArrowClockwise,
      shortcuts: ["F5"],
      watch,
      enabled: () => getState().open,
      run: async () => (await import("./store")).refreshRecent(),
    },
    {
      id: "recent.openLocation",
      icon: FolderSimple,
      watch,
      enabled: () => selectedFile() !== null,
      run: async () => (await import("../home/open")).openLocation(selectedFile()?.path ?? ""),
    },
    {
      id: "recent.selectAll",
      icon: SelectionAll,
      shortcuts: ["Ctrl+A"],
      watch,
      enabled: () => getState().open && getState().view.lines.length > 0,
      run: selectAll,
    },
    {
      id: "recent.clearSelection",
      icon: SelectionSlash,
      shortcuts: ["Esc"],
      watch,
      enabled: hasSelection,
      run: clearSelection,
    },
    {
      // Here the keys that delete files elsewhere only remove the records.
      id: "recent.forget",
      icon: X,
      shortcuts: ["Delete", "Ctrl+D"],
      watch,
      enabled: hasSelection,
      run: async () => {
        const paths = selectedItems().map(({ path }) => path);
        await (await import("../home/forget")).forget(paths);
      },
    },
    {
      id: "recent.clear",
      icon: Eraser,
      watch,
      enabled: () => getState().open && hasRecords(getState()),
      run: () => askToClear(true),
    },
  ],
  setup() {
    const start = startParams.place ?? placeOf(activeTab());
    const read = () => void page.load().catch(() => undefined);
    if (start.kind === "recent") read();
    else requestIdleCallback(read, { timeout: 5000 });
  },
});
