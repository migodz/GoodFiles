// Files on the clipboard of Windows, also those that another app has put there.
import type { ClipboardFiles } from "@goodfiles/contracts";
import { create } from "zustand";
import { call, on } from "../../core/bridge";

export const useClipboard = create<ClipboardFiles>(() => ({
  paths: [],
  effect: "copy",
  version: 0,
  content: null,
}));

export async function followClipboard(): Promise<void> {
  let changed = false;
  on("shell.clipboardChanged", (files) => {
    changed = true;
    useClipboard.setState(files);
  });
  const files = await call("shell.clipboard");
  // What was reported meanwhile is newer.
  if (!changed) useClipboard.setState(files);
}
