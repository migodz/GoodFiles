import { Button, Checkbox, Chip, IconButton, Opener, Popover } from "@goodfiles/kit";
import { FunnelSimple } from "@phosphor-icons/react";
import { useText } from "../../core/environment";
import { now } from "../../core/params";
import css from "./filter.module.css";
import {
  countTypes,
  type Filter,
  isFiltering,
  noFilter,
  PERIODS,
  type PeriodId,
  TYPES,
  type TypeId,
  toggled,
} from "./groups";
import { setFilter, useRecent } from "./store";

const periods = Object.keys(PERIODS) as PeriodId[];
const withType = (filter: Filter, type: TypeId): Filter => ({
  ...filter,
  types: toggled(filter.types, type),
});

export function FilterButton() {
  const { t } = useText();
  const active = useRecent(({ filter }) => isFiltering(filter));
  return (
    <span className={css.button}>
      <Opener
        kind="dialog"
        content={({ anchor, byKey, onClose }) => (
          <Popover
            label={t("recent.filter")}
            anchor={anchor}
            width={300}
            byKey={byKey}
            onClose={onClose}
          >
            {(close) => <Conditions close={close} />}
          </Popover>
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

function Conditions({ close }: { close: () => void }) {
  const { t, number } = useText();
  const { filter, files, folders, view } = useRecent();
  const counts = countTypes([...folders, ...(files ?? [])], filter.period, now());
  return (
    <div className={css.conditions}>
      <h3>{t("recent.type")}</h3>
      {TYPES.filter((type) => counts.has(type) || filter.types.has(type)).map((type) => (
        <div key={type} className={css.type}>
          <Checkbox
            checked={filter.types.has(type)}
            onChange={() => setFilter(withType(filter, type))}
          >
            {t(`recent.${type}`)}
          </Checkbox>
          <span className={css.count}>{number(counts.get(type) ?? 0)}</span>
        </div>
      ))}
      <h3>{t("recent.columnActivity")}</h3>
      <div className={css.periods}>
        {periods.map((period) => (
          <Chip
            key={period}
            kind="single"
            selected={filter.period === period}
            onClick={() =>
              setFilter({ ...filter, period: filter.period === period ? null : period })
            }
          >
            {t(`recent.${period}`)}
          </Chip>
        ))}
      </div>
      <div className={css.footer}>
        <span role="status">
          {t("recent.matchCount", { count: view.files + view.folders.length })}
        </span>
        <Button variant="ghost" disabled={!isFiltering(filter)} onClick={() => setFilter(noFilter)}>
          {t("recent.clearFilter")}
        </Button>
        <Button variant="primary" size="compact" onClick={close}>
          {t("recent.done")}
        </Button>
      </div>
    </div>
  );
}

/** The conditions that are set, each of which goes with a press. */
export function ActiveConditions() {
  const { t } = useText();
  const filter = useRecent((state) => state.filter);
  if (!isFiltering(filter)) return null;
  return (
    <div className={css.active}>
      {TYPES.filter((type) => filter.types.has(type)).map((type) => (
        <Chip key={type} kind="filter" selected onClick={() => setFilter(withType(filter, type))}>
          {t(`recent.${type}`)}
        </Chip>
      ))}
      {filter.period && (
        <Chip kind="filter" selected onClick={() => setFilter({ ...filter, period: null })}>
          {t(`recent.${filter.period}`)}
        </Chip>
      )}
      <Button variant="ghost" onClick={() => setFilter(noFilter)}>
        {t("recent.clearFilter")}
      </Button>
    </div>
  );
}
