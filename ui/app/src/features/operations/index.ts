import { ArrowArcLeft, ArrowArcRight } from "@phosphor-icons/react";
import { defineFeature } from "../../core/feature";
import { showError } from "../../core/notice";
import { followTasks } from "./tasks";
import { reverse } from "./undo";

export default defineFeature({
  id: "operations",
  setup: () => void followTasks().catch(showError),
  commands: [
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
  ],
});
