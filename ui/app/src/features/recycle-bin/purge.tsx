// Deleting for good what is in the recycle bin. Always asks first.
import type { ItemRef } from "@goodfiles/contracts";
import { HardDrive, Trash } from "@phosphor-icons/react";
import { useEnvironment, useText } from "../../core/environment";
import { notify } from "../../core/notice";
import { type Asking, ask } from "../operations/ask";
import { moment } from "../operations/attention";
import { ConfirmDialog } from "../operations/confirm-dialog";
import { DeleteDialog, type Doomed } from "../operations/delete-dialog";
import { perform } from "../operations/perform";
import { useDriveName } from "./drive-cards";
import css from "./purge.module.css";
import { isReturning, selectedOf, usageOf, useBin } from "./state";
import { picturedOf, scopeOf } from "./store";

const pathRef = (path: string): ItemRef => ({ kind: "path", path });

export async function purgeSelected(): Promise<void> {
  const items = selectedOf(useBin.getState());
  const ids = items.map(({ id }) => id);
  if (ids.length === 0) return;
  const shown = items
    .slice(0, 3)
    .map((item): Doomed => ({ ...picturedOf(item), name: item.name, size: item.size }));
  const total = items.some(({ size }) => size === null)
    ? ids.map(pathRef)
    : items.reduce((sum, { size }) => sum + (size ?? 0), 0);
  const { t } = useEnvironment.getState().translator;
  const yes = await ask(
    (asking) => (
      <DeleteDialog
        asking={asking}
        items={shown}
        count={ids.length}
        description={t("operations.deleteHint")}
        total={total}
      />
    ),
    moment(),
  );
  if (yes) await perform({ kind: "purge", items: ids });
}

/** Everything on the chosen drives. */
export async function emptyBin(): Promise<void> {
  // The drive that was named in the question, whatever is chosen when it is answered.
  const { drive } = useBin.getState();
  const yes = await ask((asking) => <EmptyDialog asking={asking} drive={drive} />, moment());
  if (!yes) return;
  // It can have begun while the question was open, for example in another window.
  if (isReturning()) notify({ kind: "info", text: "recycle-bin.notEmptied" });
  else await perform({ kind: "emptyRecycleBin", scope: scopeOf(drive) });
}

function EmptyDialog({ asking, drive }: { asking: Asking; drive: string | null }) {
  const { t, bytes } = useText();
  // Follows what other apps put into the bin meanwhile.
  const bins = useBin((state) => state.bins);
  const nameOf = useDriveName();
  const usage = usageOf({ bins, drive });
  const filled = (bins ?? []).filter(({ items }) => items > 0);
  // One that is switched off is not expected to contain anything.
  const isNamed = filled.length > 1 || filled.some(({ enabled }) => !enabled);
  return (
    <ConfirmDialog
      asking={asking}
      title={t("recycle-bin.emptyTitle")}
      description={t("recycle-bin.emptyDescription", {
        count: usage.items,
        size: bytes(usage.bytes),
      })}
      confirm={t("recycle-bin.emptyConfirm")}
      icon={Trash}
      danger
    >
      {drive === null && isNamed && (
        <ul className={css.drives}>
          {filled.map((bin) => (
            <li key={bin.drive}>
              <HardDrive size={18} aria-hidden />
              <span className={css.name}>{nameOf(bin.drive)}</span>
              <span className={css.count}>{t("recycle-bin.items", { count: bin.items })}</span>
              <span className={css.size}>{bytes(bin.bytes)}</span>
            </li>
          ))}
        </ul>
      )}
    </ConfirmDialog>
  );
}
