import { IconButton, Opener } from "@goodfiles/kit";
import { FunnelSimple } from "@phosphor-icons/react";
import { useText } from "../../core/environment";
import { lazyPart } from "../home/lazy-part";
import css from "./filter.module.css";
import { isFiltering } from "./groups";
import { useRecent } from "./state";

export const filterPanel = lazyPart(async () => (await import("./filter-panel")).FilterPanel);

export function FilterButton() {
  const { t } = useText();
  const active = useRecent(({ filter }) => isFiltering(filter));
  return (
    <span className={css.button}>
      <Opener
        kind="dialog"
        content={({ anchor, byKey, onClose }) => (
          <filterPanel.Part anchor={anchor} byKey={byKey} onClose={onClose} />
        )}
      >
        {(trigger) => (
          <IconButton
            icon={FunnelSimple}
            label={t(active ? "recent.filterActive" : "recent.filter")}
            {...trigger}
          />
        )}
      </Opener>
      {active && <span className={css.dot} />}
    </span>
  );
}
