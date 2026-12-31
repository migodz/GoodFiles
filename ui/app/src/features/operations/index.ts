import { useEnvironment } from "../../core/environment";
import { type CommandSpec, defineFeature } from "../../core/feature";
import { laterIcons, laterRun } from "../../core/later";
import { showError } from "../../core/notice";
import { followAttention, type Moment, moment } from "./attention";
import { followClipboard, useClipboard } from "./clipboard";
import { startRename } from "./naming/store";
import { NewButton } from "./new-button";
import { followNotifications } from "./notice-id";
import { Overlay } from "./overlay";
import {
  areOnly,
  type Chosen,
  canWrite,
  chosen,
  countSelected,
  isSingle,
  openedFolder,
  selectedKinds,
  watch,
} from "./selected";
import { canToggle, togglePanel, usePanel } from "./side-panel";
import { systemCommands } from "./system-commands";
import { followTasks } from "./tasks";

const icon = laterIcons(() => import("./icons"));

const actions = () => import("./actions");
const archives = () => import("./archive/actions");
const deletion = () => import("./deletion");
const undoing = () => import("./undo");
/** What the command works on is taken when it starts, before its code is read. */
const forChosen = (load: () => Promise<(of: Chosen) => unknown>) => laterRun(load, chosen);

const any = () => countSelected() > 0;
const anyToChange = () => any() && canWrite();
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
    followNotifications();
    // Without it, only the entries for pasting are missing.
    followClipboard().catch(() => undefined);
  },
  settings: { "operations.confirmRecycle": false },
  slots: { overlay: Overlay, toolbar: NewButton },
  commands: [
    {
      id: "operations.togglePanel",
      icon: icon("SidebarSimple"),
      shortcuts: ["Alt+P"],
      watch: [usePanel],
      enabled: canToggle,
      run: togglePanel,
    },
    {
      id: "operations.undo",
      icon: icon("ArrowArcLeft"),
      shortcuts: ["Ctrl+Z"],
      run: laterRun<Moment>(() => undoing().then((m) => m.undo), moment),
    },
    {
      id: "operations.redo",
      icon: icon("ArrowArcRight"),
      shortcuts: ["Ctrl+Y", "Ctrl+Shift+Z"],
      run: laterRun<Moment>(() => undoing().then((m) => m.redo), moment),
    },
    ...files(systemCommands),
    ...files([
      {
        id: "operations.open",
        icon: icon("ArrowSquareOut"),
        enabled: any,
        run: forChosen(() => actions().then((m) => m.open)),
      },
      {
        id: "operations.openInNewTab",
        icon: icon("AppWindow"),
        shortcuts: ["Ctrl+Shift+Enter"],
        enabled: () => any() && selectedKinds().has("folder"),
        run: forChosen(() => actions().then((m) => m.openInTabs)),
      },
      {
        id: "operations.openInNewWindow",
        icon: icon("AppWindow"),
        enabled: () => countSelected() === 1 && selectedKinds().has("folder"),
        run: forChosen(() => actions().then((m) => m.openInWindow)),
      },
      {
        id: "operations.cut",
        icon: icon("Scissors"),
        shortcuts: ["Ctrl+X"],
        enabled: () => anyToChange() && !textIsSelected(),
        run: forChosen(() => actions().then((m) => (of) => m.setClipboard(of, "move"))),
      },
      {
        id: "operations.copy",
        icon: icon("Copy"),
        shortcuts: ["Ctrl+C", "Ctrl+Insert"],
        enabled: () => any() && !textIsSelected(),
        run: forChosen(() => actions().then((m) => (of) => m.setClipboard(of, "copy"))),
      },
      {
        id: "operations.rename",
        icon: icon("CursorText"),
        within: "files",
        shortcuts: ["F2"],
        enabled: () => countSelected() === 1 && canWrite(),
        run: () => startRename(),
      },
      {
        id: "operations.moveTo",
        icon: icon("FolderSimple"),
        shortcuts: ["Ctrl+Shift+M"],
        enabled: anyToChange,
        run: forChosen(() => actions().then((m) => (of) => m.transferTo(of, "move"))),
      },
      {
        id: "operations.copyTo",
        icon: icon("CopySimple"),
        shortcuts: ["Ctrl+Shift+D"],
        enabled: any,
        run: forChosen(() => actions().then((m) => (of) => m.transferTo(of, "copy"))),
      },
      {
        id: "operations.newFolderWithSelection",
        icon: icon("FolderPlus"),
        enabled: anyToChange,
        run: forChosen(() => actions().then((m) => (of) => m.newFolder(of, true))),
      },
      {
        id: "operations.compress",
        icon: icon("FileZip"),
        enabled: anyToChange,
        run: forChosen(() => archives().then((m) => m.compress)),
      },
      // Also from a place where nothing can be written, because the dialog asks for another.
      {
        id: "operations.compressAs",
        icon: icon("FileZip"),
        enabled: any,
        run: forChosen(() => archives().then((m) => m.compressAs)),
      },
      {
        id: "operations.extractHere",
        icon: icon("FileZip"),
        enabled: () => anyToChange() && areOnly("archive"),
        run: forChosen(() => archives().then((m) => m.extractHere)),
      },
      {
        id: "operations.extractTo",
        icon: icon("FileZip"),
        enabled: () => isSingle("archive"),
        run: forChosen(() => archives().then((m) => m.extractTo)),
      },
      {
        id: "operations.share",
        icon: icon("ShareNetwork"),
        enabled: () => any() && !selectedKinds().has("folder"),
        run: forChosen(() => actions().then((m) => m.share)),
      },
      {
        id: "operations.copyPath",
        icon: icon("LinkSimple"),
        shortcuts: ["Ctrl+Shift+C"],
        enabled: () => openedFolder() !== null,
        run: forChosen(() => actions().then((m) => m.copyPath)),
      },
      {
        id: "operations.recycle",
        icon: icon("Trash"),
        within: "files",
        shortcuts: ["Delete", "Ctrl+D"],
        enabled: anyToChange,
        run: forChosen(() => deletion().then((m) => m.recycle)),
      },
      {
        id: "operations.deletePermanently",
        icon: icon("Trash"),
        within: "files",
        shortcuts: ["Shift+Delete"],
        enabled: anyToChange,
        run: forChosen(() => deletion().then((m) => m.deletePermanently)),
      },
      {
        id: "operations.createShortcut",
        enabled: anyToChange,
        run: forChosen(() => actions().then((m) => m.createShortcut)),
      },
      {
        id: "operations.newFolder",
        icon: icon("FolderPlus"),
        shortcuts: ["Ctrl+Shift+N"],
        enabled: canWrite,
        run: forChosen(() => actions().then((m) => (of) => m.newFolder(of))),
      },
      {
        id: "operations.newText",
        icon: icon("FileText"),
        enabled: canWrite,
        run: forChosen(() =>
          actions().then((m) => (of) => m.newFile(of, `${t("operations.newTextName")}.txt`)),
        ),
      },
      {
        id: "operations.newMarkdown",
        icon: icon("FileText"),
        enabled: canWrite,
        run: forChosen(() =>
          actions().then((m) => (of) => m.newFile(of, `${t("operations.newMarkdownName")}.md`)),
        ),
      },
    ]),
    {
      id: "operations.newFromClipboard",
      icon: icon("ClipboardText"),
      within: "noText",
      shortcuts: ["Ctrl+Shift+V"],
      watch: [...watch, useClipboard],
      enabled: () => canWrite() && hasContent(),
      run: forChosen(() => actions().then((m) => m.newFromClipboard)),
    },
    {
      id: "operations.paste",
      within: "noText",
      shortcuts: ["Ctrl+V", "Shift+Insert"],
      watch: [...watch, useClipboard],
      enabled: () => canWrite() && useClipboard.getState().paths.length > 0,
      run: forChosen(() => actions().then((m) => (of) => m.paste(of))),
    },
    {
      id: "operations.pasteShortcut",
      watch: [...watch, useClipboard],
      enabled: () => canWrite() && useClipboard.getState().paths.length > 0,
      run: forChosen(() => actions().then((m) => m.pasteShortcut)),
    },
  ],
});
