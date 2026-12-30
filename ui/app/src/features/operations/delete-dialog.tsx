import type { ItemRef } from "@goodfiles/contracts";
import { Trash } from "@phosphor-icons/react";
import { useText } from "../../core/environment";
import type { Asking } from "./ask";
import { ConfirmDialog, shortName } from "./confirm-dialog";
import css from "./delete-dialog.module.css";
import { MiddleName } from "./middle-name";
import { Picture, type Pictured } from "./pictures";
import { useTotal } from "./total";

export interface Doomed extends Pictured {
  name: string;
  /** `null` for a folder until it has been added up. */
  size: number | null;
}

interface Props {
  asking: Asking;
  /** The first of them, in the order of the list. */
  items: readonly Doomed[];
  count: number;
  description: string;
  /** Size of all of them, or else what has to be added up for that. */
  total: number | readonly ItemRef[];
}

const SHOWN = 3;

/** Nothing is deleted for good without it. */
export function DeleteDialog({ asking, items, count, description, total }: Props) {
  const { t, bytes } = useText();
  const [first] = items;
  const added = useTotal(asking.open && typeof total !== "number" ? total : null);
  const size = typeof total === "number" ? total : added;
  const title =
    count === 1 && first
      ? t("operations.deleteOne", { name: shortName(first.name) })
      : t("operations.deleteCount", { count });
  return (
    <ConfirmDialog
      asking={asking}
      title={title}
      description={description}
      confirm={t("operations.command.deletePermanently")}
      icon={Trash}
      danger
      aside={
        <span className={css.total}>
          {size === undefined
            ? t("operations.addingUp")
            : t("operations.total", { size: bytes(size) })}
        </span>
      }
    >
      <ul className={css.rows}>
        {items.slice(0, SHOWN).map((item) => (
          <Row key={item.id} item={item} open={asking.open} />
        ))}
        {count > SHOWN && (
          <li className={css.more}>{t("operations.moreItems", { count: count - SHOWN })}</li>
        )}
      </ul>
    </ConfirmDialog>
  );
}

function Row({ item, open }: { item: Doomed; open: boolean }) {
  const { bytes } = useText();
  const own = useTotal(open && item.size === null ? item.item : null);
  const size = item.size ?? own;
  return (
    <li className={css.row}>
      <Picture of={item} width={46} height={34} glyph={28} />
      <span className={css.name}>
        <MiddleName name={item.name} />
      </span>
      <span className={css.size}>{size !== undefined && bytes(size)}</span>
    </li>
  );
}
