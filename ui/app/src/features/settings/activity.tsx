import type { JournalEntry, McpStatus } from "@goodfiles/contracts";
import { Button, EmptyState, type Reveal, Spinner, tip, VirtualRows } from "@goodfiles/kit";
import { ClockCounterClockwise, WarningCircle } from "@phosphor-icons/react";
import { type KeyboardEvent, memo, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useText } from "../../core/environment";
import { locationAt, useLocations } from "../../core/locations";
import css from "./activity.module.css";
import { useMcpStatus } from "./assistants";
import { momentText } from "./dates";
import { describe, useJournal } from "./journal";
import { nameOf } from "./paths";

const ROW = 53;

export default function Activity() {
  const { t } = useText();
  const { entries, state, reason, undoing, read, undo } = useJournal();
  const mcp = useMcpStatus();
  const root = useRef<HTMLDivElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const end = useRef<HTMLDivElement>(null);
  const [current, setCurrent] = useState(0);
  const [reveal, setReveal] = useState<Reveal | null>(null);

  // biome-ignore lint/correctness/useExhaustiveDependencies: what was read may not fill the page
  useEffect(() => {
    if (state !== "more" || !end.current) return;
    const observer = new IntersectionObserver(
      ([entry]) => entry?.isIntersecting && void read(),
      // Before the reader gets there.
      { root: end.current.closest("[data-scroll-area]"), rootMargin: "800px 0px" },
    );
    observer.observe(end.current);
    return () => observer.disconnect();
  }, [state, entries.length, read]);

  const retried = useRef(false);
  const again = () => {
    retried.current = true;
    void read();
  };
  useEffect(() => {
    if (!retried.current || reason !== null) return;
    retried.current = false;
    // The button is gone, and the keyboard would be nowhere.
    if (root.current?.contains(document.activeElement)) return;
    (list.current ?? root.current)?.focus({ preventScroll: true });
  }, [reason]);
  const goTo = (row: number) => {
    const next = Math.max(0, Math.min(row, entries.length - 1));
    setCurrent(next);
    setReveal({ row: next });
  };
  const onKeyDown = (event: KeyboardEvent) => {
    if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
    const height = list.current?.closest("[data-scroll-area]")?.clientHeight ?? 0;
    const page = Math.max(1, Math.floor(height / ROW) - 1);
    const to = {
      ArrowDown: current + 1,
      ArrowUp: current - 1,
      PageDown: current + page,
      PageUp: current - page,
      Home: 0,
      End: entries.length - 1,
    }[event.key];
    if (to !== undefined) goTo(to);
    else if (event.key === "Enter" || event.key === " ") {
      const entry = entries[current];
      if (entry && !event.repeat) void undo(entry);
    } else return;
    event.preventDefault();
  };

  const renderRow = useCallback(
    (row: number) => {
      const entry = entries[row];
      if (!entry) return null;
      return (
        <Row
          entry={entry}
          row={row}
          current={row === current}
          busy={undoing.has(entry.id)}
          mcp={mcp ?? null}
          onUndo={undo}
        />
      );
    },
    [entries, current, undoing, mcp, undo],
  );

  const retry = (
    <Button busy={state === "reading"} onClick={again}>
      {t("settings.retry")}
    </Button>
  );
  if (reason !== null && entries.length === 0) {
    return (
      <div ref={root} className={css.activity}>
        <EmptyState
          alert
          icon={WarningCircle}
          title={t("settings.activity.failed")}
          actions={retry}
        >
          {t(reason)}
        </EmptyState>
      </div>
    );
  }
  if (state === "end" && entries.length === 0) {
    return (
      <div ref={root} tabIndex={-1} className={css.activity}>
        <EmptyState icon={ClockCounterClockwise} title={t("settings.activity.empty")} />
      </div>
    );
  }
  return (
    <div ref={root} className={css.activity}>
      <div
        ref={list}
        role="grid"
        aria-label={t("settings.privacy.activity.title")}
        aria-rowcount={state === "end" ? entries.length : -1}
        aria-activedescendant={entries.length > 0 ? rowId(current) : undefined}
        aria-busy={state === "reading"}
        tabIndex={0}
        className={css.list}
        onKeyDown={onKeyDown}
        onMouseDown={(event) => {
          const row = (event.target as Element).closest<HTMLElement>("[role='row']");
          if (row) setCurrent(Number(row.ariaRowIndex) - 1);
        }}
      >
        <VirtualRows count={entries.length} rowHeight={ROW} renderRow={renderRow} reveal={reveal} />
      </div>
      {state === "reading" && reason === null && (
        <div className={css.waiting}>
          <Spinner size={24} />
        </div>
      )}
      {reason !== null && (
        <div className={css.failed} role="alert">
          <span>{t("settings.activity.failed")}</span>
          {retry}
        </div>
      )}
      <div ref={end} className={css.end} />
    </div>
  );
}

const rowId = (row: number) => `activity-${row}`;

interface RowProps {
  entry: JournalEntry;
  row: number;
  /** The keyboard is at it. */
  current: boolean;
  busy: boolean;
  mcp: McpStatus | null;
  onUndo: (entry: JournalEntry) => void;
}

const Row = memo(function Row({ entry, row, current, busy, mcp, onUndo }: RowProps) {
  const text = useText();
  const { t } = text;
  const places = useLocations((state) => state.items);
  const { key, values } = useMemo(
    () => describe(entry, (path) => locationAt(path, places)?.label ?? nameOf(path)),
    [entry, places],
  );
  const what = t(key, values);
  const { origin } = entry.operation;
  const source = () => {
    if (origin.kind === "user") return t("settings.activity.byYou");
    if (origin.kind === "ai") return t("settings.activity.byAi");
    const app = mcp?.clients.find(({ id }) => id === origin.client)?.name;
    return app === undefined
      ? t("settings.activity.bySomeApp")
      : t("settings.activity.byApp", { app });
  };
  return (
    <div
      id={rowId(row)}
      role="row"
      aria-rowindex={row + 1}
      className={css.row}
      data-current={current || undefined}
      data-undone={entry.undone || undefined}
    >
      <div role="gridcell" className={css.text}>
        <span className={css.what} {...tip(what, { cut: true })}>
          {what}
        </span>
        <span className={css.detail}>
          {t("settings.activity.detail", {
            source: source(),
            time: momentText(new Date(entry.atMs), text),
          })}
        </span>
      </div>
      {entry.undone && (
        <span role="gridcell" className={css.undone}>
          {t("settings.activity.undone")}
        </span>
      )}
      {entry.canUndo && !entry.undone && (
        <span role="gridcell">
          <Button
            tabIndex={-1}
            busy={busy}
            // The list keeps the keyboard, because the button goes when it is done.
            onMouseDown={(event) => {
              event.preventDefault();
              event.currentTarget.closest<HTMLElement>("[role='grid']")?.focus();
            }}
            onClick={() => onUndo(entry)}
          >
            {t("settings.activity.undo")}
          </Button>
        </span>
      )}
    </div>
  );
});
