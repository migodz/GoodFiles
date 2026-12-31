import { useEnvironment } from "../../core/environment";
import { type CommandSpec, defineFeature } from "../../core/feature";
import { laterRun } from "../../core/later";
import { showError } from "../../core/notice";
import { followAttention } from "./attention";
import { followClipboard, useClipboard } from "./clipboard";
import { startRename } from "./naming/store";
import { NewButton } from "./new-button";
import { followNotifications } from "./notice-id";
import { Overlay } from "./overlay";
import {
  areOnly,
  canWrite,
  countSelected,
  isSingle,
  openedFolder,
  selectedKinds,
  watch,
} from "./selected";
import { canToggle, togglePanel, usePanel } from "./side-panel";
import { systemCommands } from "./system-commands";
import { followTasks } from "./tasks";

const actions = () => import("./actions");
const archives = () => import("./archive/actions");
const deletion = () => import("./deletion");
const reverse = laterRun(async () => (await import("./undo")).reverse);
const setClipboard = laterRun(async () => (await actions()).setClipboard);
const transferTo = laterRun(async () => (await actions()).transferTo);
const newFolder = laterRun(async () => (await actions()).newFolder);
const newFile = laterRun(async () => (await actions()).newFile);
const paste = laterRun(async () => (await actions()).paste);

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
  icons: () => import("./icons").then((m) => m.icons),
  commands: [
    {
      id: "operations.togglePanel",
      shortcuts: ["Alt+P"],
      watch: [usePanel],
      enabled: canToggle,
      run: togglePanel,
    },
    {
      id: "operations.undo",
      shortcuts: ["Ctrl+Z"],
      run: () => reverse("ops.undo"),
    },
    {
      id: "operations.redo",
      shortcuts: ["Ctrl+Y", "Ctrl+Shift+Z"],
      run: () => reverse("ops.redo"),
    },
    ...files(systemCommands),
    ...files([
      {
        id: "operations.open",
        enabled: any,
        run: laterRun(() => actions().then((m) => m.open)),
      },
      {
        id: "operations.openInNewTab",
        shortcuts: ["Ctrl+Shift+Enter"],
        enabled: () => any() && selectedKinds().has("folder"),
        run: laterRun(() => actions().then((m) => m.openInTabs)),
      },
      {
        id: "operations.openInNewWindow",
        enabled: () => countSelected() === 1 && selectedKinds().has("folder"),
        run: laterRun(() => actions().then((m) => m.openInWindow)),
      },
      {
        id: "operations.cut",
        shortcuts: ["Ctrl+X"],
        enabled: () => anyToChange() && !textIsSelected(),
        run: () => setClipboard("move"),
      },
      {
        id: "operations.copy",
        shortcuts: ["Ctrl+C", "Ctrl+Insert"],
        enabled: () => any() && !textIsSelected(),
        run: () => setClipboard("copy"),
      },
      {
        id: "operations.rename",
        within: "files",
        shortcuts: ["F2"],
        enabled: () => countSelected() === 1 && canWrite(),
        run: () => startRename(),
      },
      {
        id: "operations.moveTo",
        shortcuts: ["Ctrl+Shift+M"],
        enabled: anyToChange,
        run: () => transferTo("move"),
      },
      {
        id: "operations.copyTo",
        shortcuts: ["Ctrl+Shift+D"],
        enabled: any,
        run: () => transferTo("copy"),
      },
      {
        id: "operations.newFolderWithSelection",
        enabled: anyToChange,
        run: () => newFolder(true),
      },
      {
        id: "operations.compress",
        enabled: anyToChange,
        run: laterRun(() => archives().then((m) => m.compress)),
      },
      // Also from a place where nothing can be written, because the dialog asks for another.
      {
        id: "operations.compressAs",
        enabled: any,
        run: laterRun(() => archives().then((m) => m.compressAs)),
      },
      {
        id: "operations.extractHere",
        enabled: () => anyToChange() && areOnly("archive"),
        run: laterRun(() => archives().then((m) => m.extractHere)),
      },
      {
        id: "operations.extractTo",
        enabled: () => isSingle("archive"),
        run: laterRun(() => archives().then((m) => m.extractTo)),
      },
      {
        id: "operations.share",
        enabled: () => any() && !selectedKinds().has("folder"),
        run: laterRun(() => actions().then((m) => m.share)),
      },
      {
        id: "operations.copyPath",
        shortcuts: ["Ctrl+Shift+C"],
        enabled: () => openedFolder() !== null,
        run: laterRun(() => actions().then((m) => m.copyPath)),
      },
      {
        id: "operations.recycle",
        within: "files",
        shortcuts: ["Delete", "Ctrl+D"],
        enabled: anyToChange,
        run: laterRun(() => deletion().then((m) => m.recycle)),
      },
      {
        id: "operations.deletePermanently",
        within: "files",
        shortcuts: ["Shift+Delete"],
        enabled: anyToChange,
        run: laterRun(() => deletion().then((m) => m.deletePermanently)),
      },
      {
        id: "operations.createShortcut",
        enabled: anyToChange,
        run: laterRun(() => actions().then((m) => m.createShortcut)),
      },
      {
        id: "operations.newFolder",
        shortcuts: ["Ctrl+Shift+N"],
        enabled: canWrite,
        run: () => newFolder(),
      },
      {
        id: "operations.newText",
        enabled: canWrite,
        run: () => newFile(`${t("operations.newTextName")}.txt`),
      },
      {
        id: "operations.newMarkdown",
        enabled: canWrite,
        run: () => newFile(`${t("operations.newMarkdownName")}.md`),
      },
    ]),
    {
      id: "operations.newFromClipboard",
      within: "noText",
      shortcuts: ["Ctrl+Shift+V"],
      watch: [...watch, useClipboard],
      enabled: () => canWrite() && hasContent(),
      run: laterRun(() => actions().then((m) => m.newFromClipboard)),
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
      run: laterRun(() => actions().then((m) => m.pasteShortcut)),
    },
  ],
});
