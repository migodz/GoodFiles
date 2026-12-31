import { Button, EmptyState, Spinner, tip, VirtualRows } from "@goodfiles/kit";
import { CaretRight, WarningCircle } from "@phosphor-icons/react";
import {
  type KeyboardEvent,
  memo,
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { useText } from "../../core/environment";
import { type LicensedItem, type Licenses, type Part, partsOf, readLicenses } from "./license-list";
import css from "./licenses.module.css";

const ROW = 46;

export default function LicensesPage() {
  const { t } = useText();
  const [licenses, setLicenses] = useState<Licenses | null>(null);
  const [failed, setFailed] = useState(false);
  const [reading, setReading] = useState(false);
  const read = useCallback(async () => {
    setReading(true);
    try {
      setLicenses(await readLicenses());
    } catch {
      setFailed(true);
    }
    setReading(false);
  }, []);
  useEffect(() => void read(), [read]);

  if (licenses) return <List licenses={licenses} takesKeyboard={failed} />;
  if (!failed) {
    return (
      <div className={css.waiting}>
        <Spinner size={24} />
      </div>
    );
  }
  return (
    <EmptyState
      alert
      icon={WarningCircle}
      title={t("settings.licenses.failed")}
      actions={
        <Button busy={reading} onClick={() => void read()}>
          {t("settings.retry")}
        </Button>
      }
    >
      {t("settings.licenses.failedReason")}
    </EmptyState>
  );
}

const rowId = (row: number) => `license-${row}`;

interface ListProps {
  licenses: Licenses;
  /** The button that had it is gone. */
  takesKeyboard: boolean;
}

function List({ licenses: { items, texts }, takesKeyboard }: ListProps) {
  const { t } = useText();
  const list = useRef<HTMLDivElement>(null);
  const [current, setCurrent] = useState(0);
  const [opened, setOpened] = useState<ReadonlySet<number>>(new Set());
  /** The row that the keyboard has moved to. A new object each time. */
  const [reveal, setReveal] = useState<{ row: number } | null>(null);
  useEffect(() => {
    if (takesKeyboard) list.current?.focus({ preventScroll: true });
  }, [takesKeyboard]);
  useLayoutEffect(() => {
    if (reveal) scrollToRow(list.current, reveal.row);
  }, [reveal]);

  const toggle = useCallback((row: number, open?: boolean) => {
    setCurrent(row);
    setOpened((before) => {
      if (before.has(row) === open) return before;
      const next = new Set(before);
      if (!next.delete(row)) next.add(row);
      return next;
    });
  }, []);
  const goTo = (row: number) => {
    const next = Math.max(0, Math.min(row, items.length - 1));
    setCurrent(next);
    setReveal({ row: next });
  };
  // Page Up and Page Down scroll, because a text can be longer than the page.
  const onKeyDown = (event: KeyboardEvent) => {
    if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
    const keys: Record<string, () => void> = {
      ArrowDown: () => goTo(current + 1),
      ArrowUp: () => goTo(current - 1),
      Home: () => goTo(0),
      End: () => goTo(items.length - 1),
      ArrowRight: () => toggle(current, true),
      ArrowLeft: () => toggle(current, false),
      Enter: () => event.repeat || toggle(current),
      " ": () => event.repeat || toggle(current),
    };
    const act = keys[event.key];
    if (!act) return;
    event.preventDefault();
    act();
  };
  return (
    <div
      ref={list}
      role="grid"
      aria-label={t("settings.about.licenses")}
      aria-rowcount={items.length + opened.size}
      aria-activedescendant={rowId(current)}
      tabIndex={0}
      className={css.list}
      onKeyDown={onKeyDown}
    >
      {partsOf(items.length, opened).map((part, above) => (
        <Rows
          key={part.key}
          part={part}
          above={above}
          current={current}
          licenses={{ items, texts }}
          onToggle={toggle}
        />
      ))}
    </div>
  );
}

interface RowsProps {
  part: Part;
  /** Number of texts above. */
  above: number;
  current: number;
  licenses: Licenses;
  onToggle: (row: number) => void;
}

function Rows({ part, above, current, licenses: { items, texts }, onToggle }: RowsProps) {
  const { first, count, opened } = part;
  const last = first + count - 1;
  const here = current >= first && current <= last ? current : -1;
  const renderRow = useCallback(
    (index: number) => {
      const row = first + index;
      const item = items[row];
      return (
        item && (
          <Row
            item={item}
            row={row}
            position={row + above + 1}
            current={row === here}
            opened={opened && row === last}
            onToggle={onToggle}
          />
        )
      );
    },
    [items, first, last, above, here, opened, onToggle],
  );
  return (
    <>
      <div role="presentation" data-first={first} data-count={count}>
        <VirtualRows count={count} rowHeight={ROW} renderRow={renderRow} />
      </div>
      {opened && (
        <div role="row" aria-rowindex={last + above + 2} className={css.opened}>
          <div role="gridcell">
            {items[last]?.text.map((at) => (
              <p key={at}>{texts[at]}</p>
            ))}
          </div>
        </div>
      )}
    </>
  );
}

interface RowProps {
  item: LicensedItem;
  row: number;
  /** Among all rows, from 1. */
  position: number;
  /** The keyboard is at it. */
  current: boolean;
  opened: boolean;
  onToggle: (row: number) => void;
}

const Row = memo(function Row({ item, row, position, current, opened, onToggle }: RowProps) {
  const { t } = useText();
  const { name, version, license, onDemand } = item;
  return (
    // biome-ignore lint/a11y/useKeyWithClickEvents: the list has the keys
    <div
      id={rowId(row)}
      role="row"
      aria-rowindex={position}
      aria-expanded={opened}
      tabIndex={-1}
      className={css.row}
      data-current={current || undefined}
      onMouseDown={(event) => {
        // The list keeps the keyboard.
        event.preventDefault();
        event.currentTarget.closest<HTMLElement>("[role='grid']")?.focus({ preventScroll: true });
      }}
      onClick={() => onToggle(row)}
    >
      <span role="gridcell" className={css.name} {...tip(name, { cut: true })}>
        {name}
      </span>
      <span role="gridcell" className={css.version}>
        {version}
      </span>
      <span role="gridcell" className={css.version}>
        {onDemand && t("settings.licenses.onDemand")}
      </span>
      <span role="gridcell" className={css.license} {...tip(license, { cut: true })}>
        {license}
      </span>
      <CaretRight size={15} aria-hidden className={css.arrow} />
    </div>
  );
});

/** The row may not be drawn yet, but those in one part stand at equal distances. */
function scrollToRow(list: HTMLElement | null, row: number): void {
  const view = list?.closest<HTMLElement>("[data-scroll-area]");
  const parts = [...(list?.querySelectorAll<HTMLElement>("[data-first]") ?? [])];
  const part = parts.findLast(({ dataset }) => Number(dataset.first) <= row);
  if (!view || !part) return;
  const within = (row - Number(part.dataset.first)) * ROW;
  const top = part.getBoundingClientRect().top + within - view.getBoundingClientRect().top;
  const covered = Number.parseFloat(getComputedStyle(view).getPropertyValue("--covered-bottom"));
  const bottom = view.clientHeight - (covered || 0) - ROW;
  if (row === 0) view.scrollTop = 0;
  else if (top < 0) view.scrollTop += top;
  else if (top > bottom) view.scrollTop += top - bottom;
}
