import { Button, ConfirmDialog } from "@goodfiles/kit";
import { useState } from "react";
import { call } from "../../core/bridge";
import { useText } from "../../core/environment";
import { showError, showNotice, useNotice } from "../../core/notice";
import { SettingRow } from "./rows";

const NAME = "settings.privacy.clear";

/** Each with the message for when it fails. */
const PARTS: readonly [failed: string, clear: () => Promise<unknown>][] = [
  [`${NAME}.failedRecent`, () => call("library.clearRecent")],
  [`${NAME}.failedSearches`, () => call("library.clearSearchHistory")],
  [`${NAME}.failedActivity`, () => call("ops.clearJournal")],
  [`${NAME}.failedTags`, () => call("library.clearTagChanges")],
  [`${NAME}.failedFolders`, () => call("browse.clearCached")],
];

const noticeClosed = (): Promise<void> =>
  new Promise((resolve) => {
    if (!useNotice.getState().open) return resolve();
    const stop = useNotice.subscribe(({ open }) => {
      if (open) return;
      stop();
      resolve();
    });
  });

async function clearAll(): Promise<void> {
  const failures: [text: string, error: unknown][] = [];
  for (const [failed, clear] of PARTS) {
    try {
      await clear();
    } catch (error) {
      failures.push([failed, error]);
    }
  }
  if (failures.length === 0) showNotice({ kind: "success", text: `${NAME}.done` });
  void tell(failures);
}

/** There is room for one notice at a time. */
async function tell(failures: readonly [text: string, error: unknown][]): Promise<void> {
  for (const [text, error] of failures) {
    showError(error, text);
    await noticeClosed();
  }
}

export function ClearHistory() {
  const { t } = useText();
  const [confirming, setConfirming] = useState(false);
  const [clearing, setClearing] = useState(false);
  const clear = async () => {
    setConfirming(false);
    setClearing(true);
    await clearAll();
    setClearing(false);
  };
  return (
    <SettingRow name={NAME}>
      <Button destructive busy={clearing} onClick={() => setConfirming(true)}>
        {t(`${NAME}.button`)}
      </Button>
      <ConfirmDialog
        open={confirming}
        width={500}
        danger
        title={t(`${NAME}.confirmTitle`)}
        description={t(`${NAME}.confirmDescription`)}
        confirm={t(`${NAME}.confirm`)}
        cancel={t("settings.cancel")}
        onClose={() => setConfirming(false)}
        onConfirm={() => void clear()}
      />
    </SettingRow>
  );
}
