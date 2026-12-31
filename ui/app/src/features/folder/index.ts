import {
  ArrowClockwise,
  ArrowUp,
  SelectionAll,
  SelectionSlash,
  SortAscending,
  StopCircle,
} from "@phosphor-icons/react";
import { defineFeature } from "../../core/feature";
import { FolderPage } from "./folder-page";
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

const isOpen = () => useFolder.getState().listing !== null;

export default defineFeature({
  id: "folder",
  setup,
  pages: { folder: FolderPage },
  // The list of files handles them, see `folder-page.tsx`.
  keys: [
    {
      id: "folder.open",
      group: "files",
      shortcuts: ["Enter"],
      also: ["Shift+Enter", "Ctrl+Enter", "Ctrl+Shift+Enter"],
    },
    { id: "folder.step", group: "files", shortcuts: ["Up", "Down"] },
    { id: "folder.ends", group: "files", shortcuts: ["Home", "End"] },
    { id: "folder.pages", group: "files", shortcuts: ["PageUp", "PageDown"] },
    {
      id: "folder.extend",
      group: "files",
      shortcuts: ["Shift+Up", "Shift+Down"],
      also: [
        ...["Shift+Home", "Shift+End", "Shift+PageUp", "Shift+PageDown"],
        ...["Ctrl+Shift+Up", "Ctrl+Shift+Down", "Ctrl+Shift+Home", "Ctrl+Shift+End"],
        ...["Ctrl+Shift+PageUp", "Ctrl+Shift+PageDown"],
      ],
    },
    {
      id: "folder.move",
      group: "files",
      shortcuts: ["Ctrl+Up", "Ctrl+Down"],
      also: ["Ctrl+Home", "Ctrl+End", "Ctrl+PageUp", "Ctrl+PageDown"],
    },
    {
      id: "folder.toggle",
      group: "files",
      shortcuts: ["Ctrl+Space"],
      also: ["Ctrl+Shift+Space"],
    },
  ],
  commands: [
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
