import { Button, Checkbox } from "@goodfiles/kit";
import { useEffect, useState } from "react";
import { call } from "../../../core/bridge";
import { useText } from "../../../core/environment";
import { locationOf, useLocations } from "../../../core/locations";
import { askUntil } from "../../../core/requests";
import type { Asking } from "../ask";
import { Dialog } from "../dialog";
import { PlaceField } from "../place-field";
import { shortName } from "../short-name";
import css from "./archive.module.css";
import type { Archive } from "./unlock";

export interface Destination {
  target: string;
  openWhenDone: boolean;
}

interface Props {
  asking: Asking;
  archive: Archive;
  /** Where the archive is. */
  folder: string;
  target: string;
  onConfirm: (destination: Destination) => void;
}

interface Contents {
  files: number;
  bytes: number;
}

/** `undefined` while it is being read, `null` when it cannot be told. */
function useContents({ item }: Archive): Contents | null | undefined {
  const [contents, setContents] = useState<Contents | null>();
  useEffect(() => {
    const leaving = new AbortController();
    const { signal } = leaving;
    askUntil(
      signal,
      (request) => call("media.preview", { item, request }),
      (request) => call("media.cancelPreview", { request }),
    ).then(
      ({ preview }) => {
        if (signal.aborted) return;
        const isKnown = preview.kind === "archive" && !preview.namesEncrypted;
        setContents(isKnown ? preview : null);
      },
      () => signal.aborted || setContents(null),
    );
    return () => leaving.abort();
  }, [item]);
  return contents;
}

export function ExtractDialog({ asking, archive, folder, target: proposed, onConfirm }: Props) {
  const { open, answer } = asking;
  const { t, bytes } = useText();
  const [target, setTarget] = useState(proposed);
  const [openWhenDone, setOpenWhenDone] = useState(true);
  const contents = useContents(archive);
  const locations = useLocations((state) => state.items);
  const free = locationOf(target, locations)?.freeBytes ?? Number.POSITIVE_INFINITY;
  const isTooMuch = !!contents && contents.bytes > free;
  const confirm = () => {
    if (isTooMuch) return;
    onConfirm({ target, openWhenDone });
    answer(true);
  };
  const summary = contents && {
    count: contents.files,
    size: bytes(contents.bytes),
  };
  return (
    <Dialog
      open={open}
      title={t("operations.archive.extractTitle", { name: shortName(archive.name) })}
      description={
        contents !== null && (
          <>
            {summary ? (
              t("operations.archive.extractSummary", summary)
            ) : (
              <span className={css.pending} />
            )}
            {isTooMuch && (
              <span role="alert" className={css.problem}>
                {t("error.diskFull")}
              </span>
            )}
          </>
        )
      }
      width={480}
      onClose={() => answer(false)}
      onSubmit={confirm}
      footer={
        <>
          <Button size="large" onClick={() => answer(false)}>
            {t("operations.cancel")}
          </Button>
          <Button
            size="large"
            variant="primary"
            type="submit"
            disabled={isTooMuch}
            data-initial-focus
          >
            {t("operations.archive.extractStart")}
          </Button>
        </>
      }
    >
      <div className={css.form}>
        <PlaceField
          label={t("operations.archive.extractTo")}
          path={target}
          from={folder}
          onChange={setTarget}
        />
        <Checkbox checked={openWhenDone} onChange={setOpenWhenDone}>
          {t("operations.archive.openWhenDone")}
        </Checkbox>
      </div>
    </Dialog>
  );
}
