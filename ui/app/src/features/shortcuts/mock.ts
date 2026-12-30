import type { CommandGroup, CommandSpec } from "../../core/feature";
import { features, installFeatures } from "../../core/feature";
import type { MockHandlers } from "../../core/mock";
import { startParams } from "../../core/params";

/** Commands of features that may not be there yet, to see the lists as a whole. */
const sample: readonly (readonly [CommandGroup, string, ...string[]])[] = [
  ["search", "searchAll", "Ctrl+Enter"],
  ["search", "searchContents", "Ctrl+Shift+F"],
  ["search", "aiActions", "Ctrl+J"],
  ["files", "open", "Enter"],
  ["files", "preview", "Space"],
  ["files", "rename", "F2"],
  ["files", "moveTo", "Ctrl+Shift+M"],
  ["files", "copyTo", "Ctrl+Shift+D"],
  ["files", "newFolder", "Ctrl+Shift+N"],
  ["files", "copyPath", "Ctrl+Shift+C"],
  ["files", "properties", "Alt+Enter"],
  ["files", "undo", "Ctrl+Z"],
  ["files", "redo", "Ctrl+Y", "Ctrl+Shift+Z"],
  ["files", "delete", "Delete", "Ctrl+D"],
  ["navigation", "editPath", "Ctrl+L", "Alt+D", "F4"],
  ["navigation", "goHome", "Alt+Home"],
  ["windows", "reopenTab", "Ctrl+Shift+T"],
  ["windows", "openSplitView", "Ctrl+\\"],
  ["windows", "togglePreview", "Alt+P"],
  ["view", "viewList", "Ctrl+1"],
  ["view", "viewGallery", "Ctrl+2"],
  ["view", "viewColumns", "Ctrl+3"],
  ["view", "viewTimeline", "Ctrl+4"],
  ["view", "zoomIn", "Ctrl++", "Ctrl+="],
  ["view", "zoomOut", "Ctrl+-"],
  ["view", "fullScreen", "F11"],
  ["viewer", "previousImage", "Left", "PageUp"],
  ["viewer", "nextImage", "Right", "PageDown"],
  ["viewer", "rotateImage", "Ctrl+R"],
];

if (["every-shortcut", "shortcut-list"].includes(startParams.state ?? "")) {
  const commands = sample.map(
    ([group, name, ...shortcuts]): CommandSpec => ({
      id: `sample.${name}`,
      group,
      shortcuts,
      run: () => {},
    }),
  );
  installFeatures([
    ...features(),
    { id: "sample", commands, keys: [{ id: "sample.filterFolder", group: "search" }] },
  ]);
}

export default {} satisfies MockHandlers;
