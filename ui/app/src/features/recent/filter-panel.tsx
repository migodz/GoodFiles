import { Button, Checkbox, Chip, Popover } from "@goodfiles/kit";
import { type KeyboardEvent, type RefObject, useLayoutEffect, useRef } from "react";
import { useText } from "../../core/environment";
import { keepFocus } from "../../core/focus";
import { now } from "../../core/params";
import css from "./filter.module.css";
import {
  countTypes,
  type Filter,
  isFiltering,
  PERIODS,
  TYPES,
  type TypeId,
  toggled,
} from "./groups";
import { noFilter, useRecent } from "./state";
import { changeFilter, setFilter } from "./store";

const withType = (filter: Filter, type: TypeId): Filter => ({
  ...filter,
  types: toggled(filter.types, type),
});

interface PanelProps {
  anchor: Element;
  byKey: boolean;
  onClose: () => void;
}

export function FilterPanel({ anchor, byKey, onClose }: PanelProps) {
  const { t } = useText();
  return (
    <Popover label={t("recent.filter")} anchor={anchor} width={300} byKey={byKey} onClose={onClose}>
      {(close) => <Conditions close={close} />}
    </Popover>
  );
}

const controlsOf = (part: Element) => [...part.querySelectorAll<HTMLElement>("input, button")];
const STEPS: Partial<Record<string, number>> = {
  ArrowDown: 1,
  ArrowRight: 1,
  ArrowUp: -1,
  ArrowLeft: -1,
};

/** Tab stops once in each part, where the keyboard was last. Arrow keys go through all of them. */
function useParts(box: RefObject<HTMLElement | null>) {
  const parts = () => [...(box.current?.querySelectorAll("[data-part]") ?? [])];
  const stopAt = (part: Element, control: HTMLElement | undefined) => {
    for (const each of controlsOf(part)) each.tabIndex = each === control ? 0 : -1;
  };
  // After every drawing, because types come and go with the period.
  useLayoutEffect(() => {
    for (const part of parts()) {
      const controls = controlsOf(part);
      const now = controls.find((each) => each === document.activeElement);
      const marked = controls.filter((each) => each.tabIndex === 0);
      stopAt(part, now ?? (marked.length === 1 ? marked[0] : controls[0]));
    }
  });
  return {
    onFocus: (event: { target: Element }) => {
      const part = event.target.closest("[data-part]");
      if (part) stopAt(part, event.target as HTMLElement);
    },
    onKeyDown: (event: KeyboardEvent) => {
      if (event.ctrlKey || event.altKey || event.metaKey || event.shiftKey) return;
      const by = STEPS[event.key];
      const target = event.target as HTMLElement;
      if (by !== undefined) {
        event.preventDefault();
        const controls = parts().flatMap(controlsOf);
        controls[controls.indexOf(target) + by]?.focus();
      } else if (event.key === "Enter" && target.matches("input")) {
        event.preventDefault();
        if (!event.repeat) target.click();
      }
    },
  };
}

function Conditions({ close }: { close: () => void }) {
  const { t, number } = useText();
  const { filter, files, folders, view } = useRecent();
  const counts = countTypes([...folders, ...(files ?? [])], filter.period, now());
  const box = useRef<HTMLDivElement>(null);
  const keys = useParts(box);
  return (
    <div ref={box} className={css.conditions} {...keys}>
      <h3>{t("recent.type")}</h3>
      <div data-part>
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
      </div>
      <h3>{t("recent.columnActivity")}</h3>
      <div className={css.periods} data-part>
        {PERIODS.map((period) => (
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
      <div className={css.footer} data-part>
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
  const { types, period } = useRecent((state) => state.filter);
  const box = useRef<HTMLDivElement>(null);
  const set = [
    ...TYPES.filter((type) => types.has(type)).map((type) => ({
      id: type,
      without: withType({ types, period }, type),
    })),
    ...(period ? [{ id: period, without: { types, period: null } }] : []),
  ];
  const change = (filter: Filter, at: number) => {
    changeFilter(filter);
    // The button is gone, and the keyboard goes on to the next one, or else to the list.
    requestAnimationFrame(() => {
      const left = box.current?.querySelectorAll<HTMLElement>("[aria-pressed]");
      if (left?.length) left[Math.min(at, left.length - 1)]?.focus({ preventScroll: true });
      else keepFocus();
    });
  };
  return (
    <div ref={box} className={css.active}>
      {set.map(({ id, without }, at) => (
        <Chip key={id} kind="filter" selected onClick={() => change(without, at)}>
          {t(`recent.${id}`)}
        </Chip>
      ))}
      <Button variant="ghost" onClick={() => change(noFilter, 0)}>
        {t("recent.clearFilter")}
      </Button>
    </div>
  );
}
