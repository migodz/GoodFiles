import type { FileKind } from "@goodfiles/contracts";
import {
  AppWindow,
  ArrowArcLeft,
  ArrowArcRight,
  ArrowSquareOut,
  ClipboardText,
  Copy,
  CopySimple,
  CursorText,
  FileText,
  FileZip,
  FolderPlus,
  FolderSimple,
  LinkSimple,
  Scissors,
  ShareNetwork,
  SidebarSimple,
  Trash,
} from "@phosphor-icons/react";
import { useEnvironment } from "../../core/environment";
import { type CommandSpec, defineFeature } from "../../core/feature";
import { showError } from "../../core/notice";
import {
  copyPath,
  createShortcut,
  newFile,
  newFolder,
  newFromClipboard,
  open,
  openInTabs,
  openInWindow,
  paste,
  pasteShortcut,
  setClipboard,
  share,
  transferTo,
} from "./actions";
import { compress, compressAs, extractHere, extractTo } from "./archive/actions";
import { followAttention } from "./attention";
import { followClipboard, useClipboard } from "./clipboard";
import { watchConflicts } from "./conflict/store";
import { deletePermanently, recycle } from "./deletion";
import { startRename } from "./naming/store";
import { NewButton } from "./new-button";
import { Overlay } from "./overlay";
import { tellProgress } from "./progress-notice";
import { canWrite, countSelected, openedFolder, selectedKinds, watch } from "./selected";
import { canToggle, togglePanel, usePanel } from "./side-panel";
import { systemCommands } from "./system";
import { followTasks } from "./tasks";
import { reverse } from "./undo";

const any = () => countSelected() > 0;
const anyToChange = () => any() && canWrite();
/** Whether everything that is selected is of these kinds. */
const only = (...kinds: FileKind[]) => {
  const found = selectedKinds();
  return found.size > 0 && [...found].every((kind) => kinds.includes(kind));
};
/** There is something to paste, be it files, text or a picture. */
const hasContent = () => {
  const { paths, content } = useClipboard.getState();
  return paths.length > 0 || content !== null;
};
const t = (key: string) => useEnvironment.getState().translator.t(key);
/** Ctrl C is then for the text. */
const textIsSelected = () => getSelection()?.isCollapsed === false;

/** For the folder on screen and what is selected in it. */
const files = (commands: Omit<Extract<CommandSpec, { watch: unknown }>, "watch">[]) =>
  commands.map((command): CommandSpec => ({ within: "noText", ...command, watch }));

export default defineFeature({
  id: "operations",
  setup: () => {
    followAttention();
    followTasks().catch(showError);
    watchConflicts();
    tellProgress();
    // Without it, only the entries for pasting are missing.
    followClipboard().catch(() => undefined);
  },
  settings: { "operations.confirmRecycle": false },
  slots: { overlay: Overlay, toolbar: NewButton },
  commands: [
    {
      id: "operations.togglePanel",
      icon: SidebarSimple,
      shortcuts: ["Alt+P"],
      watch: [usePanel],
      enabled: canToggle,
      run: togglePanel,
    },
    {
      id: "operations.undo",
      icon: ArrowArcLeft,
      shortcuts: ["Ctrl+Z"],
      run: () => reverse("ops.undo"),
    },
    {
      id: "operations.redo",
      icon: ArrowArcRight,
      shortcuts: ["Ctrl+Y", "Ctrl+Shift+Z"],
      run: () => reverse("ops.redo"),
    },
    ...files(systemCommands),
    ...files([
      { id: "operations.open", icon: ArrowSquareOut, enabled: any, run: () => open() },
      {
        id: "operations.openInNewTab",
        icon: AppWindow,
        shortcuts: ["Ctrl+Shift+Enter"],
        enabled: () => any() && selectedKinds().has("folder"),
        run: openInTabs,
      },
      {
        id: "operations.openInNewWindow",
        icon: AppWindow,
        enabled: () => countSelected() === 1 && selectedKinds().has("folder"),
        run: openInWindow,
      },
      {
        id: "operations.cut",
        icon: Scissors,
        shortcuts: ["Ctrl+X"],
        enabled: () => anyToChange() && !textIsSelected(),
        run: () => setClipboard("move"),
      },
      {
        id: "operations.copy",
        icon: Copy,
        shortcuts: ["Ctrl+C", "Ctrl+Insert"],
        enabled: () => any() && !textIsSelected(),
        run: () => setClipboard("copy"),
      },
      {
        id: "operations.rename",
        within: "files",
        icon: CursorText,
        shortcuts: ["F2"],
        enabled: () => countSelected() === 1 && canWrite(),
        run: () => startRename(),
      },
      {
        id: "operations.moveTo",
        icon: FolderSimple,
        shortcuts: ["Ctrl+Shift+M"],
        enabled: anyToChange,
        run: () => transferTo("move"),
      },
      {
        id: "operations.copyTo",
        icon: CopySimple,
        shortcuts: ["Ctrl+Shift+D"],
        enabled: any,
        run: () => transferTo("copy"),
      },
      {
        id: "operations.newFolderWithSelection",
        icon: FolderPlus,
        enabled: anyToChange,
        run: () => newFolder(true),
      },
      { id: "operations.compress", icon: FileZip, enabled: anyToChange, run: compress },
      // Also from a place where nothing can be written, because the dialog asks for another.
      { id: "operations.compressAs", icon: FileZip, enabled: any, run: compressAs },
      {
        id: "operations.extractHere",
        icon: FileZip,
        enabled: () => anyToChange() && only("archive"),
        run: extractHere,
      },
      {
        id: "operations.extractTo",
        icon: FileZip,
        enabled: () => countSelected() === 1 && only("archive"),
        run: extractTo,
      },
      {
        id: "operations.share",
        icon: ShareNetwork,
        enabled: () => any() && !selectedKinds().has("folder"),
        run: share,
      },
      {
        id: "operations.copyPath",
        icon: LinkSimple,
        shortcuts: ["Ctrl+Shift+C"],
        enabled: () => openedFolder() !== null,
        run: copyPath,
      },
      {
        id: "operations.recycle",
        within: "files",
        icon: Trash,
        shortcuts: ["Delete", "Ctrl+D"],
        enabled: anyToChange,
        run: recycle,
      },
      {
        id: "operations.deletePermanently",
        within: "files",
        icon: Trash,
        shortcuts: ["Shift+Delete"],
        enabled: anyToChange,
        run: deletePermanently,
      },
      {
        id: "operations.createShortcut",
        enabled: anyToChange,
        run: createShortcut,
      },
      {
        id: "operations.newFolder",
        icon: FolderPlus,
        shortcuts: ["Ctrl+Shift+N"],
        enabled: canWrite,
        run: () => newFolder(),
      },
      {
        id: "operations.newText",
        icon: FileText,
        enabled: canWrite,
        run: () => newFile(`${t("operations.newTextName")}.txt`),
      },
      {
        id: "operations.newMarkdown",
        icon: FileText,
        enabled: canWrite,
        run: () => newFile(`${t("operations.newMarkdownName")}.md`),
      },
    ]),
    {
      id: "operations.newFromClipboard",
      within: "noText",
      icon: ClipboardText,
      shortcuts: ["Ctrl+Shift+V"],
      watch: [...watch, useClipboard],
      enabled: () => canWrite() && hasContent(),
      run: newFromClipboard,
    },
    {
      id: "operations.paste",
      within: "noText",
      shortcuts: ["Ctrl+V", "Shift+Insert"],
      watch: [...watch, useClipboard],
      enabled: () => canWrite() && useClipboard.getState().paths.length > 0,
      run: () => paste(),
    },
    {
      id: "operations.pasteShortcut",
      watch: [...watch, useClipboard],
      enabled: () => canWrite() && useClipboard.getState().paths.length > 0,
      run: pasteShortcut,
    },
  ],
});
