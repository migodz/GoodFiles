import type { ItemRef } from "@goodfiles/contracts";
import { Checkbox } from "@goodfiles/kit";
import { Trash } from "@phosphor-icons/react";
import { useState } from "react";
import { useText } from "../../core/environment";
import type { Asking } from "./ask";
import { ConfirmDialog } from "./confirm-dialog";
import css from "./delete-dialog.module.css";
import { MiddleName } from "./middle-name";
import { Picture, type Pictured } from "./pictures";
import { shortName } from "./short-name";
import { Size } from "./size";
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

const known = (bytes: number) => ({ bytes, unreadable: 0 });

/** Nothing is deleted for good without it. */
export function DeleteDialog({ asking, items, count, description, total }: Props) {
  const { t } = useText();
  const [first] = items;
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
      aside={<Total of={total} open={asking.open} />}
    >
      <Rows items={items} count={count} open={asking.open} />
    </ConfirmDialog>
  );
}

interface RecycleProps extends Omit<Props, "description"> {
  /** Whether to ask the next time as well. */
  onAsk: (again: boolean) => void;
}

/** Only when the settings ask for it, because recycling can be undone. */
export function RecycleDialog({ asking, items, count, total, onAsk }: RecycleProps) {
  const { t } = useText();
  const [never, setNever] = useState(false);
  return (
    <ConfirmDialog
      asking={asking}
      title={t("operations.confirmRecycle", { count })}
      description={<Total of={total} open={asking.open} />}
      confirm={t("operations.command.recycle")}
      aside={
        <Checkbox
          checked={never}
          onChange={(value) => {
            setNever(value);
            onAsk(!value);
          }}
        >
          {t("operations.dontAskAgain")}
        </Checkbox>
      }
    >
      <Rows items={items} count={count} open={asking.open} />
    </ConfirmDialog>
  );
}

function Total({ of, open }: { of: Props["total"]; open: boolean }) {
  const { t, bytes } = useText();
  const added = useTotal(open && typeof of !== "number" ? of : null);
  const all = typeof of === "number" ? known(of) : added;
  return (
    <span className={css.total}>
      {all ? (
        <Size of={all} as={(size) => t("operations.total", { size: bytes(size) })} />
      ) : (
        t("operations.addingUp")
      )}
    </span>
  );
}

function Rows({ items, count, open }: { items: readonly Doomed[]; count: number; open: boolean }) {
  const { t } = useText();
  return (
    <ul className={css.rows}>
      {items.slice(0, SHOWN).map((item) => (
        <Row key={item.id} item={item} open={open} />
      ))}
      {count > SHOWN && (
        <li className={css.more}>{t("operations.moreItems", { count: count - SHOWN })}</li>
      )}
    </ul>
  );
}

function Row({ item, open }: { item: Doomed; open: boolean }) {
  const added = useTotal(open && item.size === null ? item.item : null);
  const own = item.size === null ? added : known(item.size);
  return (
    <li className={css.row}>
      <Picture of={item} width={46} height={34} glyph={28} />
      <span className={css.name}>
        <MiddleName name={item.name} />
      </span>
      <span className={css.size}>{own && <Size of={own} />}</span>
    </li>
  );
}
