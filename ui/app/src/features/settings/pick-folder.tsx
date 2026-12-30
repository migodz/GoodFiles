import type { PickParams } from "@goodfiles/contracts";
import { Button } from "@goodfiles/kit";
import { Plus } from "@phosphor-icons/react";
import { useState } from "react";
import { call } from "../../core/bridge";
import { showError } from "../../core/notice";

interface Props {
  /** The text of the button. */
  label: string;
  /** Message that says why it is not available. */
  reason?: string | undefined;
  className?: string | undefined;
  onPick: (path: string) => void;
}

/** Asks for a folder with the window that Windows has for that. */
export function PickFolder({ label, reason, className, onPick }: Props) {
  const [picking, setPicking] = useState(false);
  const pick = async () => {
    setPicking(true);
    try {
      const wanted: PickParams = { kind: "folder", suggestedName: null, extensions: [] };
      const { path } = await call("shell.pick", wanted);
      if (path !== null) onPick(path);
    } catch (error) {
      showError(error);
    }
    setPicking(false);
  };
  return (
    <div className={className} data-pick>
      <Button
        disabled={reason !== undefined}
        reason={reason}
        onClick={() => picking || void pick()}
      >
        <Plus size={14} aria-hidden />
        {label}
      </Button>
    </div>
  );
}

/** Finds a control of a list by the folder that it belongs to, and gives it the keyboard. */
export function focusFolder(list: HTMLElement | null, path: string | undefined): void {
  const row = [...(list?.querySelectorAll<HTMLElement>("[data-folder]") ?? [])].find(
    ({ dataset }) => dataset.folder === path,
  );
  const control = (row ?? list?.querySelector("[data-pick]"))?.querySelector("button");
  control?.focus();
}

/** Gives the keyboard to the folder after this one, before it is gone. */
export function focusNext(list: HTMLElement | null, path: string): void {
  const rows = [...(list?.querySelectorAll<HTMLElement>("[data-folder]") ?? [])];
  const at = rows.findIndex(({ dataset }) => dataset.folder === path);
  focusFolder(list, rows[at + 1]?.dataset.folder);
}
