import type { JournalEntry } from "@goodfiles/contracts";
import { Menu, tip } from "@goodfiles/kit";
import {
  ArrowSquareOut,
  Broom,
  CheckCircle,
  Copy,
  type Icon,
  Prohibit,
  SealCheck,
  WarningCircle,
} from "@phosphor-icons/react";
import { type KeyboardEvent, memo, useEffect, useRef, useState } from "react";
import { call } from "../../core/bridge";
import { useText } from "../../core/environment";
import { showError } from "../../core/notice";
import { now } from "../../core/params";
import { useListDate } from "../operations/path-text";
import { parentPath } from "../operations/paths";
import { openTarget } from "./actions";
import { clearHistory, loadOlder, useHistory } from "./history";
import css from "./records.module.css";
import { OperationGlyph, Route } from "./route";
import { placeOfMenu } from "./task-menu";
import { useWords } from "./words";

const ENDS: Record<string, { icon: Icon; label: string }> = {
  done: { icon: CheckCircle, label: "transfers.completed" },
  cancelled: { icon: Prohibit, label: "transfers.cancelled" },
  partial: { icon: WarningCircle, label: "transfers.failed" },
  failed: { icon: WarningCircle, label: "transfers.failed" },
};

const VERIFIED = { icon: SealCheck, label: "transfers.verified" };

/** What can be shown in the folder: the only item, or the archive. A folder can hide the rest. */
function itemsOf({ operation: { kind, target, source, sample, chosenItems } }: JournalEntry) {
  if (kind === "compress") return target ? [target] : [];
  const folder = target ?? source;
  return folder && sample && chosenItems <= 1 ? [`${folder.replace(/\\$/, "")}\\${sample}`] : [];
}

/** Such a date is longer, and then the column is wider for all of them. */
const isOfAnotherYear = (ms: number) => new Date(ms).getFullYear() !== now().getFullYear();

interface Props {
  entry: JournalEntry;
  /** The one that the Tab key reaches. */
  stop: boolean;
  onFocus: (id: string) => void;
}

const Record = memo(function Record({ entry, stop, onFocus }: Props) {
  const { t, bytes } = useText();
  const words = useWords();
  const date = useListDate();
  const [menu, setMenu] = useState<ReturnType<typeof placeOfMenu> | null>(null);
  const { operation, atMs, state, verified } = entry;
  const { source, target, kind } = operation;
  const folder = kind === "compress" && target ? parentPath(target) : (target ?? source);
  const end = verified && state === "done" ? VERIFIED : (ENDS[state] ?? ENDS.done);
  const name = words.name(operation, entry.items);
  const open = () => openTarget(folder, itemsOf(entry));
  const onKeyDown = (event: KeyboardEvent) => {
    if (event.key !== "Enter" || event.repeat) return;
    event.preventDefault();
    open();
  };
  if (!end) return null;
  const { icon: Glyph } = end;
  const { skippedItems } = entry;
  const label =
    state === "done" && skippedItems > 0
      ? t("transfers.completedPartly", { count: skippedItems })
      : t(end.label);
  return (
    <>
      <li
        className={css.record}
        tabIndex={stop ? 0 : -1}
        onFocus={() => onFocus(entry.id)}
        onDoubleClick={open}
        onKeyDown={onKeyDown}
        onContextMenu={(event) => setMenu(placeOfMenu(event))}
      >
        <OperationGlyph operation={operation} size={28} />
        <div className={css.what}>
          <span className={css.name} {...tip(name, { cut: true })}>
            {name}
          </span>
          <Route operation={operation} />
        </div>
        <span className={css.size}>{entry.bytes > 0 && bytes(entry.bytes)}</span>
        <span className={css.date} data-long={isOfAnotherYear(atMs) || undefined}>
          {date(atMs, now())}
        </span>
        <span className={css.state} data-state={state} {...tip(label)}>
          <Glyph size={18} role="img" aria-label={label} />
        </span>
      </li>
      {menu && folder && (
        <Menu
          label={name}
          anchor={menu}
          start={menu.start}
          onClose={() => setMenu(null)}
          entries={[
            {
              id: "open",
              label: t("transfers.openTarget"),
              icon: ArrowSquareOut,
              onSelect: open,
            },
            {
              id: "path",
              label: t("transfers.copyPath"),
              icon: Copy,
              onSelect: () =>
                void call("shell.setClipboardText", { text: target ?? folder }).catch(showError),
            },
            "divider",
            {
              id: "clear",
              label: t("transfers.clear"),
              icon: Broom,
              onSelect: () => void clearHistory().catch(showError),
            },
          ]}
        />
      )}
    </>
  );
});

/** The end of the list: older records are read shortly before they can be seen. */
function Older() {
  const end = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!end.current) return;
    const observer = new IntersectionObserver(
      ([seen]) => seen?.isIntersecting && void loadOlder().catch(showError),
      { root: end.current.closest("[data-scroll-area]"), rootMargin: "600px" },
    );
    observer.observe(end.current);
    return () => observer.disconnect();
  }, []);
  return <div ref={end} />;
}

/** The arrow keys go from one record to the next. */
export function Records() {
  const { t } = useText();
  const { entries, more } = useHistory();
  const [current, setCurrent] = useState<string | null>(null);
  const stop = entries.find(({ id }) => id === current) ?? entries[0];

  const onKeyDown = (event: KeyboardEvent<HTMLElement>) => {
    if (event.altKey || event.ctrlKey || event.shiftKey || !stop) return;
    const at = entries.indexOf(stop);
    const last = entries.length - 1;
    const to = {
      ArrowDown: Math.min(at + 1, last),
      ArrowUp: Math.max(at - 1, 0),
      Home: 0,
      End: last,
    }[event.key];
    if (to === undefined) return;
    event.preventDefault();
    event.currentTarget.querySelectorAll("li")[to]?.focus();
  };
  return (
    <>
      <h2 className={css.title}>{t("transfers.completed")}</h2>
      <ul className={css.records} onKeyDown={onKeyDown}>
        {entries.map((entry) => (
          <Record key={entry.id} entry={entry} stop={entry === stop} onFocus={setCurrent} />
        ))}
      </ul>
      {more && <Older key={entries.length} />}
    </>
  );
}
