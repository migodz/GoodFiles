import { defineFeature } from "../../core/feature";
import { laterRun } from "../../core/later";
import { canWrite, countSelected, watch } from "../operations/selected";
import { isShown, useShown } from "./shown";

export default defineFeature({
  id: "rename",
  icons: () => import("./icons").then((m) => m.icons),
  commands: [
    {
      id: "rename.open",
      within: "noText",
      shortcuts: ["F2"],
      watch: [...watch, useShown],
      enabled: () => !isShown() && canWrite() && countSelected() > 1,
      run: laterRun(() => import("./batch-rename").then((m) => m.openForSelected)),
    },
    {
      id: "rename.apply",
      shortcuts: ["Ctrl+Enter"],
      watch: [useShown],
      enabled: isShown,
      run: () => useShown.getState().page?.apply(),
    },
    {
      id: "rename.close",
      shortcuts: ["Esc"],
      watch: [useShown],
      enabled: isShown,
      run: () => useShown.getState().page?.close(),
    },
  ],
});
