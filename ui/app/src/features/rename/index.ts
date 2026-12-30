import { Check, X } from "@phosphor-icons/react";
import { defineFeature } from "../../core/feature";
import { useShown } from "./batch-rename";

const isShown = () => useShown.getState().page !== null;

export default defineFeature({
  id: "rename",
  commands: [
    {
      id: "rename.apply",
      icon: Check,
      shortcuts: ["Ctrl+Enter"],
      watch: [useShown],
      enabled: isShown,
      run: () => useShown.getState().page?.apply(),
    },
    {
      id: "rename.close",
      icon: X,
      shortcuts: ["Esc"],
      watch: [useShown],
      enabled: isShown,
      run: () => useShown.getState().page?.close(),
    },
  ],
});
