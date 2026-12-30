import type { TextRange } from "@goodfiles/contracts";
import { FileName, type Reveal, tip, VirtualRows } from "@goodfiles/kit";
import tokens from "@goodfiles/tokens/tokens.json";
import { ArrowRight, CheckSquare, Square, WarningCircle } from "@phosphor-icons/react";
import {
  type KeyboardEvent,
  type RefObject,
  useCallback,
  useState,
  useSyncExternalStore,
} from "react";
import { useStore } from "zustand";
import { useText } from "../../core/environment";
import { useNameReason } from "../operations/name-reason";
import { extensionStart, type NameProblem } from "../operations/names";
import { Picture } from "../operations/pictures";
import css from "./name-list.module.css";
import type { NewName } from "./rules";
import {
  isAboutItem,
  type Mark,
  newNameOf,
  type RenameItem,
  type SessionActions,
  type SessionStore,
} from "./session";

const compact = matchMedia(`(max-height: ${tokens.layout.compactHeight - 1}px)`);
const watchCompact = (changed: () => void) => {
  compact.addEventListener("change", changed);
  return () => compact.removeEventListener("change", changed);
};

interface Props {
  session: SessionStore;
  actions: SessionActions;
  scroller: RefObject<HTMLDivElement | null>;
}

export function NameList({ session, actions, scroller }: Props) {
  const { t } = useText();
  const state = useStore(session);
  const [reveal, setReveal] = useState<Reveal | null>(null);
  const rowHeight = useSyncExternalStore(watchCompact, () => compact.matches) ? 46 : 52;
  const { items, chosen, rules, current, marks } = state;

  // biome-ignore lint/correctness/useExhaustiveDependencies: what a new name depends on
  const renderRow = useCallback(
    (row: number) => {
      const item = items[row];
      if (!item) return null;
      return (
        <Row
          row={row}
          item={item}
          chosen={chosen[row] === 1}
          name={newNameOf(state, row)}
          mark={marks.get(row)}
          current={row === current}
          actions={actions}
        />
      );
    },
    [items, chosen, rules, current, marks],
  );

  const onKeyDown = (event: KeyboardEvent) => {
    if (event.altKey || event.shiftKey) return;
    if (event.ctrlKey) {
      if (event.key.toLowerCase() !== "a") return;
      event.preventDefault();
      return actions.chooseAll();
    }
    if (event.key === " ") {
      event.preventDefault();
      if (!event.repeat && items.length > 0) actions.toggle(current);
      return;
    }
    const page = Math.floor((scroller.current?.clientHeight ?? 0) / rowHeight) - 1;
    const target = {
      ArrowDown: current + 1,
      ArrowUp: current - 1,
      PageDown: current + page,
      PageUp: current - page,
      Home: 0,
      End: items.length - 1,
    }[event.key];
    if (target === undefined) return;
    event.preventDefault();
    actions.goTo(target);
    setReveal({ row: session.getState().current });
  };

  return (
    <>
      <div className={css.columns}>
        <button type="button" className={css.all} onClick={actions.toggleAll}>
          {t("rename.selectAll")}
        </button>
        <span className={css.oldHead}>{t("rename.currentName")}</span>
        <span>{t("rename.newName")}</span>
      </div>
      <div
        role="listbox"
        aria-label={t("rename.title")}
        aria-multiselectable="true"
        aria-activedescendant={`rename-row-${current}`}
        tabIndex={0}
        className={css.list}
        onKeyDown={onKeyDown}
      >
        <VirtualRows
          count={items.length}
          rowHeight={rowHeight}
          renderRow={renderRow}
          reveal={reveal}
        />
      </div>
    </>
  );
}

interface RowProps {
  row: number;
  item: RenameItem;
  chosen: boolean;
  name: NewName;
  mark: Mark | undefined;
  current: boolean;
  actions: SessionActions;
}

function Row({ row, item, chosen, name, mark, current, actions }: RowProps) {
  const { t } = useText();
  const nameReason = useNameReason();
  const reasonOf = (of: Mark, name: string) =>
    of === "unreadable"
      ? t("rename.unreadable")
      : isAboutItem(of)
        ? t(of)
        : nameReason(of as NameProblem | "taken", name);
  const Check = chosen ? CheckSquare : Square;
  const shown = chosen ? name.text : item.name;
  const stem = chosen ? name.stem : extensionStart(item.name, item.kind === "folder");
  const problem = chosen ? mark : undefined;
  return (
    <div
      id={`rename-row-${row}`}
      role="option"
      tabIndex={-1}
      aria-selected={chosen}
      aria-label={t(problem ? "rename.rowProblem" : "rename.row", {
        from: item.name,
        to: shown,
        problem: problem ? reasonOf(problem, shown) : "",
      })}
      data-current={current || undefined}
      data-off={!chosen || undefined}
      className={css.row}
      onMouseDown={(event) => {
        // The list keeps the keyboard, not the row.
        event.preventDefault();
        event.currentTarget
          .closest<HTMLElement>("[role='listbox']")
          ?.focus({ preventScroll: true });
        if (event.button === 0) actions.goTo(row);
      }}
    >
      {/* biome-ignore lint/a11y: the space bar does the same */}
      <span className={css.check} data-on={chosen || undefined} onClick={() => actions.toggle(row)}>
        <Check size={20} weight={chosen ? "fill" : "regular"} aria-hidden />
      </span>
      <Picture
        of={{ ...item, id: item.path, modifiedMs: item.modifiedMs ?? 0 }}
        width={44}
        height={34}
        glyph={22}
      />
      <span className={css.oldName} {...tip(item.name, { cut: true })}>
        {item.name}
      </span>
      <ArrowRight className={css.arrow} size={14} aria-hidden />
      <span className={css.newName}>
        <FileName
          name={shown}
          extension={shown.slice(stem)}
          highlights={chosen ? rangesOf(name) : []}
        />
        {problem && (
          <span className={css.problem} {...tip(reasonOf(problem, shown))}>
            <WarningCircle size={14} aria-hidden />
            {t(labelOf(problem))}
          </span>
        )}
      </span>
    </div>
  );
}

function labelOf(mark: Mark): string {
  if (mark === "taken") return "rename.duplicate";
  return isAboutItem(mark) ? "rename.refused" : "rename.invalid";
}

/** The parts that a rule has made. */
function rangesOf({ pieces }: NewName): TextRange[] {
  const ranges: TextRange[] = [];
  let start = 0;
  for (const { text, rule } of pieces) {
    if (rule !== null) ranges.push({ start, end: start + text.length });
    start += text.length;
  }
  return ranges;
}
