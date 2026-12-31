import type { PickParams } from "@goodfiles/contracts";
import { Button, ConfirmDialog } from "@goodfiles/kit";
import { useState } from "react";
import { call } from "../../core/bridge";
import { useText } from "../../core/environment";
import { inHost } from "../../core/host";
import { notify, showError } from "../../core/notice";
import css from "./backup.module.css";
import { codeOf } from "./host-errors";
import { nameOf } from "./paths";
import { restoreDefaults } from "./restore";
import { SettingRow } from "./rows";

const BACKUP = "settings.about.backup";
const RESTORE = "settings.about.restore";

/**
 * The host still takes what AI and other applications may read from a file, see `NOT_IN_FILES`
 * in the contract. Until it does not, nothing is imported there.
 */
const CAN_IMPORT = !inHost;

async function exportTo(path: string): Promise<void> {
  try {
    await call("settings.export", { path });
    notify({ kind: "success", text: `${BACKUP}.exported`, values: { name: nameOf(path) } });
  } catch (error) {
    showError(error, `${BACKUP}.exportFailed`);
  }
}

/** What the file has changed arrives as `settings.changed`. The answer is not all there is. */
async function importFrom(path: string): Promise<void> {
  try {
    await call("settings.import", { path });
    notify({ kind: "success", text: `${BACKUP}.imported` });
  } catch (error) {
    if (codeOf(error) !== "corrupt") return showError(error);
    notify({ kind: "error", text: `${BACKUP}.importFailed`, values: { name: nameOf(path) } });
  }
}

export function Backup() {
  const { t } = useText();
  const [busy, setBusy] = useState<"import" | "export" | null>(null);
  const run = async (
    which: "import" | "export",
    wanted: PickParams,
    use: (path: string) => Promise<void>,
  ) => {
    if (busy) return;
    setBusy(which);
    try {
      const { path } = await call("shell.pick", wanted);
      if (path !== null) await use(path);
    } catch (error) {
      showError(error);
    }
    setBusy(null);
  };
  const extensions = ["json"];
  const suggestedName = t(`${BACKUP}.fileName`);
  return (
    <SettingRow name={BACKUP}>
      <span className={css.buttons}>
        {CAN_IMPORT && (
          <Button
            busy={busy === "import"}
            onClick={() =>
              void run("import", { kind: "file", suggestedName: null, extensions }, importFrom)
            }
          >
            {t(`${BACKUP}.import`)}
          </Button>
        )}
        <Button
          busy={busy === "export"}
          onClick={() =>
            void run("export", { kind: "saveFile", suggestedName, extensions }, exportTo)
          }
        >
          {t(`${BACKUP}.export`)}
        </Button>
      </span>
    </SettingRow>
  );
}

export function Restore() {
  const { t } = useText();
  const [confirming, setConfirming] = useState(false);
  const [restoring, setRestoring] = useState(false);
  const restore = async () => {
    setConfirming(false);
    setRestoring(true);
    try {
      const { shortcutTaken, failure } = await restoreDefaults();
      if (failure) showError(failure, `${RESTORE}.failed`);
      else {
        notify({
          kind: "success",
          text: `${RESTORE}.done`,
          ...(shortcutTaken && { detail: `${RESTORE}.shortcutTaken` }),
        });
      }
    } catch (error) {
      showError(error, "notice.settingNotSaved");
    }
    setRestoring(false);
  };
  return (
    <SettingRow name={RESTORE}>
      <Button busy={restoring} onClick={() => setConfirming(true)}>
        {t(`${RESTORE}.button`)}
      </Button>
      <ConfirmDialog
        open={confirming}
        width={500}
        title={t(`${RESTORE}.confirmTitle`)}
        description={t(`${RESTORE}.confirmDescription`)}
        confirm={t(`${RESTORE}.confirm`)}
        cancel={t("settings.cancel")}
        onClose={() => setConfirming(false)}
        onConfirm={() => void restore()}
      />
    </SettingRow>
  );
}
