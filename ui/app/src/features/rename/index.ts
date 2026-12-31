import { defineFeature } from "../../core/feature";
import { laterIcons, laterRun } from "../../core/later";
import { type Chosen, canWrite, chosen, countSelected, watch } from "../operations/selected";
import { isShown, useShown } from "./shown";

const icon = laterIcons(() => import("./icons"));

export default defineFeature({
  id: "rename",
  commands: [
    {
      id: "rename.open",
      icon: icon("CursorText"),
      within: "noText",
      shortcuts: ["F2"],
      watch: [...watch, useShown],
      enabled: () => !isShown() && canWrite() && countSelected() > 1,
      run: laterRun<Chosen>(() => import("./batch-rename").then((m) => m.openForSelected), chosen),
    },
    {
      id: "rename.apply",
      icon: icon("Check"),
      shortcuts: ["Ctrl+Enter"],
      watch: [useShown],
      enabled: isShown,
      run: () => useShown.getState().page?.apply(),
    },
    {
      id: "rename.close",
      icon: icon("X"),
      shortcuts: ["Esc"],
      watch: [useShown],
      enabled: isShown,
      run: () => useShown.getState().page?.close(),
    },
  ],
});
