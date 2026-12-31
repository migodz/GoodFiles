import { Button, ConfirmDialog } from "@goodfiles/kit";
import { useState } from "react";
import { call } from "../../core/bridge";
import { useText } from "../../core/environment";
import { closeNotice, MOST_NOTICES, notify, showError, useNotices } from "../../core/notice";
import { clearJournal } from "./journal";
import { SettingRow } from "./rows";

const NAME = "settings.privacy.clear";

/** Each with the message for when it fails. */
const PARTS: readonly [failed: string, clear: () => Promise<unknown>][] = [
  [`${NAME}.failedRecent`, () => call("library.clearRecent")],
  [`${NAME}.failedSearches`, () => call("library.clearSearchHistory")],
  [`${NAME}.failedActivity`, clearJournal],
  [`${NAME}.failedTags`, () => call("library.clearTagChanges")],
  [`${NAME}.failedFolders`, () => call("browse.clearCached")],
];

/** Not more than fit on screen, so that none takes the place of another one. */
const roomForNotice = (): Promise<void> =>
  new Promise((resolve) => {
    const isRoom = () =>
      useNotices.getState().notices.filter(({ leaving }) => !leaving).length < MOST_NOTICES;
    if (isRoom()) return resolve();
    const stop = useNotices.subscribe(() => {
      if (!isRoom()) return;
      stop();
      resolve();
    });
  });

/** Counts how often it was asked for. What failed before counts no more the next time. */
let turn = 0;

async function clearAll(): Promise<void> {
  turn += 1;
  const own = turn;
  const texts = PARTS.map(([failed]) => failed);
  for (const { id, text } of useNotices.getState().notices) {
    if (texts.includes(text)) closeNotice(id);
  }
  const failures: [text: string, error: unknown][] = [];
  for (const [failed, clear] of PARTS) {
    try {
      await clear();
    } catch (error) {
      failures.push([failed, error]);
    }
  }
  if (own !== turn) return;
  if (failures.length === 0) notify({ kind: "success", text: `${NAME}.done` });
  void tell(failures);
}

async function tell(failures: readonly [text: string, error: unknown][]): Promise<void> {
  const own = turn;
  for (const [text, error] of failures) {
    await roomForNotice();
    if (own !== turn) return;
    showError(error, text);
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
      <Button
        destructive
        busy={clearing}
        describedBy={`${NAME}.note`}
        onClick={() => setConfirming(true)}
      >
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
