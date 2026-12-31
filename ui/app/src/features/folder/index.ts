import {
  ArrowClockwise,
  ArrowUp,
  List,
  SelectionAll,
  SelectionSlash,
  SortAscending,
  StopCircle,
} from "@phosphor-icons/react";
import { defineFeature } from "../../core/feature";
import { FolderPage } from "./folder-page";
import { ListView } from "./list-view";
import {
  clearSelection,
  isReading,
  openParent,
  parentOf,
  refresh,
  selectAll,
  setup,
  sortBy,
  stopReading,
  useFolder,
} from "./store";
import { viewCommand } from "./views";

const isOpen = () => useFolder.getState().listing !== null;

export default defineFeature({
  id: "folder",
  setup,
  pages: { folder: FolderPage },
  folderViews: [{ id: "folder.list", icon: List, order: 1, component: ListView }],
  settings: { "folder.defaultView": "list" },
  commands: [
    viewCommand("folder.showAsList", "folder.list", List, "Ctrl+1"),
    {
      id: "folder.refresh",
      icon: ArrowClockwise,
      shortcuts: ["F5"],
      watch: [useFolder],
      enabled: () => useFolder.getState().path !== null,
      run: refresh,
    },
    {
      id: "folder.up",
      icon: ArrowUp,
      shortcuts: ["Alt+Up"],
      watch: [useFolder],
      enabled: () => parentOf(useFolder.getState().path ?? "") !== null,
      run: openParent,
    },
    {
      id: "folder.sortByName",
      icon: SortAscending,
      watch: [useFolder],
      enabled: isOpen,
      run: () => sortBy("name"),
    },
    {
      id: "folder.sortByModified",
      icon: SortAscending,
      watch: [useFolder],
      enabled: isOpen,
      run: () => sortBy("modified"),
    },
    {
      id: "folder.sortBySize",
      icon: SortAscending,
      watch: [useFolder],
      enabled: isOpen,
      run: () => sortBy("size"),
    },
    {
      id: "folder.selectAll",
      icon: SelectionAll,
      shortcuts: ["Ctrl+A"],
      watch: [useFolder],
      enabled: isOpen,
      run: selectAll,
    },
    {
      id: "folder.clearSelection",
      icon: SelectionSlash,
      shortcuts: ["Esc"],
      watch: [useFolder],
      enabled: () => useFolder.getState().selection.size > 0,
      run: clearSelection,
    },
    {
      id: "folder.stop",
      icon: StopCircle,
      shortcuts: ["Esc"],
      watch: [useFolder],
      enabled: () => isReading(useFolder.getState()),
      run: stopReading,
    },
  ],
});
