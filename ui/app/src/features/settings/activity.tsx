import type { JournalEntry, McpStatus } from "@goodfiles/contracts";
import {
  Button,
  EmptyState,
  isCut,
  type Reveal,
  Spinner,
  showTip,
  tip,
  VirtualRows,
} from "@goodfiles/kit";
import { ClockCounterClockwise, WarningCircle } from "@phosphor-icons/react";
import {
  type KeyboardEvent,
  memo,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { useText } from "../../core/environment";
import { locationAt, useLocations } from "../../core/locations";
import { notify } from "../../core/notice";
import { shortName } from "../../core/short-name";
import css from "./activity.module.css";
import { useMcpStatus } from "./assistants";
import { momentText } from "./dates";
import { useFitted, useWidth } from "./fit";
import { describe, takeBack, useChanges, useJournal } from "./journal";
import { nameOf } from "./paths";

const ROW = 53;

export default function Activity() {
  const { t } = useText();
  const { entries, state, reason, read } = useJournal();
  const { undoing, undone } = useChanges();
  const { now: mcp } = useMcpStatus();
  const root = useRef<HTMLDivElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const end = useRef<HTMLDivElement>(null);
  const width = useWidth(root);
  const [chosen, setCurrent] = useState(0);
  // There are fewer after they were cleared.
  const current = Math.max(0, Math.min(chosen, entries.length - 1));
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
  const empty = state === "end" && entries.length === 0;
  useLayoutEffect(() => {
    // The list had the keyboard, and is gone.
    if (empty && document.activeElement === document.body) root.current?.focus();
  }, [empty]);
  // biome-ignore lint/correctness/useExhaustiveDependencies: only when more was read
  useLayoutEffect(() => {
    if (document.activeElement !== list.current) return;
    const view = list.current?.closest("[data-scroll-area]")?.getBoundingClientRect();
    const row = document.getElementById(rowId(current))?.getBoundingClientRect();
    // The last row was in sight, and is under the faded end now that others follow it.
    if (view && row && row.top < view.bottom && row.bottom > view.top) setReveal({ row: current });
  }, [entries.length]);

  /** Counts, so that the same words are read out again. */
  const [taken, setTaken] = useState(0);
  useEffect(
    () =>
      useChanges.subscribe((now, before) => {
        if (now.undone.size > before.undone.size) setTaken((count) => count + 1);
      }),
    [],
  );
  const undo = (entry: JournalEntry) => {
    const { kind } = entry.operation;
    if (entry.undone || undone.has(entry.id)) setTaken((count) => count + 1);
    else if (entry.canUndo) void takeBack(entry);
    else {
      const deleted = kind === "deletePermanently" || kind === "purge";
      const text = `settings.activity.${deleted ? "finalDeleted" : "final"}`;
      notify({ id: "settings-activity-final", kind: "info", text });
    }
  };

  const goTo = (row: number) => {
    const next = Math.max(0, Math.min(row, entries.length - 1));
    setCurrent(next);
    setReveal({ row: next });
    // Once it is on screen.
    requestAnimationFrame(() => showWhole(next));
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
      if (entry && !event.repeat) undo(entry);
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
          undone={entry.undone || undone.has(entry.id)}
          mcp={mcp ?? null}
          width={width}
        />
      );
    },
    [entries, current, undoing, undone, mcp, width],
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
  if (empty) {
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
        onFocus={(event) => event.target.matches(":focus-visible") && showWhole(current)}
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
          <div className={css.text}>
            <span className={css.what}>{t("settings.activity.failedMore")}</span>
            <span className={css.reason}>{t(reason)}</span>
          </div>
          {retry}
        </div>
      )}
      <span role="status" className={css.spoken}>
        {taken > 0 && <span key={taken}>{t("settings.activity.undone")}</span>}
      </span>
      <div ref={end} className={css.end} />
    </div>
  );
}

const rowId = (row: number) => `activity-${row}`;

/** What of a row does not fit, for those who are at it with the keyboard. */
function showWhole(row: number): void {
  const texts = document.getElementById(rowId(row))?.querySelectorAll<HTMLElement>("[data-tip]");
  showTip([...(texts ?? [])].find((text) => !text.dataset.tipCut || isCut(text)) ?? null);
}

interface RowProps {
  entry: JournalEntry;
  row: number;
  /** The keyboard is at it. */
  current: boolean;
  busy: boolean;
  undone: boolean;
  mcp: McpStatus | null;
  /** Of the whole list. */
  width: number;
}

const Row = memo(function Row({ entry, row, current, busy, undone, mcp, width }: RowProps) {
  const text = useText();
  const { t } = text;
  const places = useLocations((state) => state.items);
  const { key, values } = useMemo(
    () => describe(entry, (path) => locationAt(path, places)?.label ?? nameOf(path)),
    [entry, places],
  );
  const what = t(key, values);
  const box = useRef<HTMLSpanElement>(null);
  // Its end can say what was done, so the names in it give way.
  const say = (room: number) => {
    const names = Object.entries(values).map(([name, value]) => [
      name,
      typeof value === "string" ? shortName(value, room) : value,
    ]);
    return t(key, Object.fromEntries(names));
  };
  const hasButton = entry.canUndo && !undone;
  const fitted = useFitted(box, what, say, `${width} ${hasButton}`);
  const { origin } = entry.operation;
  const source = () => {
    if (origin.kind === "user") return t("settings.activity.byYou");
    if (origin.kind === "ai") return t("settings.activity.byAi");
    const app = mcp?.clients.find(({ id }) => id === origin.client)?.name;
    return app === undefined
      ? t("settings.activity.bySomeApp")
      : t("settings.activity.byApp", { app });
  };
  const time = momentText(new Date(entry.atMs), text);
  const detail = t("settings.activity.detail", { source: source(), time });
  return (
    <div
      id={rowId(row)}
      role="row"
      aria-rowindex={row + 1}
      className={css.row}
      data-current={current || undefined}
      data-undone={undone || undefined}
    >
      <div role="gridcell" className={css.text}>
        <span ref={box} className={css.what} {...tip(what, { cut: fitted === null })}>
          {fitted === null ? (
            what
          ) : (
            <>
              <span aria-hidden="true">{fitted}</span>
              <span className={css.spoken}>{what}</span>
            </>
          )}
        </span>
        <span className={css.detail} {...tip(detail, { cut: true })}>
          {detail}
        </span>
      </div>
      {undone && (
        <span role="gridcell" className={css.undone}>
          {t("settings.activity.undone")}
        </span>
      )}
      {hasButton && (
        <span role="gridcell">
          <Button
            tabIndex={-1}
            busy={busy}
            // The list keeps the keyboard, because the button goes when it is done.
            onMouseDown={(event) => {
              event.preventDefault();
              event.currentTarget.closest<HTMLElement>("[role='grid']")?.focus();
            }}
            onClick={() => void takeBack(entry)}
          >
            {t("settings.activity.undo")}
          </Button>
        </span>
      )}
    </div>
  );
});
