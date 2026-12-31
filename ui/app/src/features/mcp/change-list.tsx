import type { ProposedChange } from "@goodfiles/contracts";
import { Checkbox, FileGlyph, ScrollArea, showTip, TagLabel, tip } from "@goodfiles/kit";
import { ArrowRight } from "@phosphor-icons/react";
import {
  type FocusEvent,
  type KeyboardEvent,
  memo,
  type ReactNode,
  useCallback,
  useDeferredValue,
  useId,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { useText } from "../../core/environment";
import { nameOf, parentOf } from "../settings/paths";
import css from "./change-list.module.css";
import type { Chosen, Group, Review } from "./changes";
import { LongName } from "./long-name";
import { PathLine } from "./path-line";
import { widthOf } from "./texts";
import { Thumb, Thumbs, useThumbs } from "./thumbs";

interface Props {
  review: Review;
  chosen: Chosen;
  /** Missing while the answer is on its way. */
  onChange: ((change: (chosen: Chosen) => Chosen) => void) | undefined;
}

type Press = (row: ProposedChange | Group) => void;

/** One of the rows can be reached with Tab, and the arrow keys go on from there. */
function useOneStop(first: string) {
  const [stop, setStop] = useState(first);
  const onKeyDown = (event: KeyboardEvent<HTMLElement>) => {
    if (event.ctrlKey || event.altKey || event.shiftKey || event.metaKey) return;
    const boxes = [...event.currentTarget.querySelectorAll<HTMLElement>("input")];
    const at = boxes.indexOf(event.target as HTMLElement);
    const to = { ArrowDown: at + 1, ArrowUp: at - 1, Home: 0, End: boxes.length - 1 }[event.key];
    if (at < 0 || to === undefined) return;
    event.preventDefault();
    boxes[Math.min(Math.max(to, 0), boxes.length - 1)]?.focus();
  };
  return { stop, setStop, onKeyDown };
}

const keyOf = (row: ProposedChange | Group): string =>
  "id" in row ? `change-${row.id}` : `group-${row.items[0]?.id}`;

/** More than there is room for. The dialog opens with them, and has the others right after that. */
const FIRST = 16;
const soonAll = <T,>(rows: readonly T[], isAll: boolean) => (isAll ? rows : rows.slice(0, FIRST));

/** Every change of the request, by the folder that it goes to. */
export function ChangeList({ review, chosen, onChange }: Props) {
  const isAll = useDeferredValue(true, false);
  const { groups, folders, renames } = review;
  const scroller = useRef<HTMLDivElement>(null);
  const all = [...groups.flatMap((group) => [group, ...group.items]), ...folders, ...renames];
  const { stop, setStop, onKeyDown } = useOneStop(all[0] ? keyOf(all[0]) : "");
  const thumbs = useThumbs(renames);

  /** The dialog gives the keyboard to the first row. A tooltip then would lie over the next ones. */
  const wasGiven = useRef(false);
  const onFocus = ({ target }: FocusEvent) => {
    const box = target.closest<HTMLElement>("[data-box]");
    if (wasGiven.current && box && target.matches(":focus-visible")) showTip(box);
    wasGiven.current = true;
  };

  // The rows keep the same function, so that a press draws only what it changes.
  const press = useRef<Press>(() => undefined);
  useLayoutEffect(() => {
    press.current = (row) =>
      onChange?.((now) =>
        "id" in row ? review.choose(now, [row.id], !now.has(row.id)) : review.toggleGroup(row, now),
      );
  });
  const onPress = useCallback<Press>((row) => press.current(row), []);

  const rowOf = (row: ProposedChange) => ({
    change: row,
    on: chosen.has(row.id),
    problem: review.problem(row.id)?.code,
    stop: stop === keyOf(row),
    onStop: setStop,
    onPress,
  });
  return (
    <div className={css.list}>
      <div className={css.wide}>
        <ScrollArea scroller={scroller} className={css.scroller}>
          {/* biome-ignore lint/a11y/noStaticElementInteractions: keys for the boxes in it */}
          <div onKeyDown={onKeyDown} onFocus={onFocus}>
            <Thumbs value={thumbs}>
              {soonAll(groups, isAll).map((group) => (
                <section key={keyOf(group)} className={css.group}>
                  <FolderRow
                    target={group.target}
                    row={group}
                    isNew={group.created !== null}
                    state={review.stateOf(group, chosen)}
                    count={group.items.length}
                    stop={stop === keyOf(group)}
                    onStop={setStop}
                    onPress={onPress}
                  />
                  {soonAll(group.items, isAll).map((item) => (
                    <MoveRow key={item.id} {...rowOf(item)} />
                  ))}
                </section>
              ))}
              {soonAll(folders, isAll).map((folder) => {
                const { on, problem, ...row } = rowOf(folder);
                return (
                  <section key={folder.id} className={css.group}>
                    <FolderRow
                      {...row}
                      row={folder}
                      target={folder.path}
                      isNew
                      state={problem ? "never" : on ? "all" : "none"}
                      problem={problem}
                    />
                  </section>
                );
              })}
              {soonAll(renames, isAll).map((item) => (
                <RenameRow key={item.id} {...rowOf(item)} />
              ))}
            </Thumbs>
          </div>
        </ScrollArea>
      </div>
    </div>
  );
}

interface BoxProps {
  row: ProposedChange | Group;
  state: ReturnType<Review["stateOf"]>;
  /** The full paths, which the row has no room for. */
  details: string;
  labelledBy: string;
  describedBy: string;
  stop: boolean;
  onStop: (key: string) => void;
  onPress: Press;
}

/** The tooltip has the details for those who use the keyboard. */
function Box({ row, state, details, stop, onStop, onPress, ...about }: BoxProps) {
  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: hears of the box in it
    <span className={css.box} {...tip(details)} data-box onFocus={() => onStop(keyOf(row))}>
      <Checkbox
        checked={state === "all"}
        mixed={state === "some"}
        disabled={state === "never"}
        tabIndex={stop ? 0 : -1}
        onChange={() => onPress(row)}
        {...about}
      />
    </span>
  );
}

/** A row can be pressed anywhere, not only on its box. */
function Row(props: { className: string | undefined; off: boolean; children: ReactNode }) {
  const { className, off, children } = props;
  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: the box in it has the keys
    // biome-ignore lint/a11y/useKeyWithClickEvents: the box in it has the keys
    <div
      className={`${css.row} ${className}`}
      data-off={off || undefined}
      onClick={(event) => {
        if ((event.target as Element).closest("label")) return;
        const box = event.currentTarget.querySelector<HTMLElement>("input");
        box?.focus();
        box?.click();
      }}
    >
      {children}
    </div>
  );
}

/** Why a change cannot be made, below its name. */
function Problem({ id, code }: { id: string; code: string | undefined }) {
  const { t } = useText();
  if (!code) return null;
  const text = t(`error.${code}`);
  return (
    <span id={id} className={css.problem} {...tip(text, { cut: true })}>
      {text}
    </span>
  );
}

interface FolderRowProps {
  row: ProposedChange | Group;
  target: string;
  isNew: boolean;
  state: ReturnType<Review["stateOf"]>;
  count?: number;
  problem?: string | undefined;
  stop: boolean;
  onStop: (key: string) => void;
  onPress: Press;
}

const FolderRow = memo(function FolderRow(props: FolderRowProps) {
  const { row, target, isNew, state, count, problem, stop, onStop, onPress } = props;
  const { t } = useText();
  const id = useId();
  const parent = parentOf(target);
  return (
    <Row className={css.folder} off={state === "none" || state === "never"}>
      <Box
        row={row}
        state={state}
        details={target}
        labelledBy={`${id}-name`}
        describedBy={`${id}-path ${id}-new ${id}-problem`}
        stop={stop}
        onStop={onStop}
        onPress={onPress}
      />
      <span id={`${id}-path`} hidden>
        {target}
      </span>
      <FileGlyph kind="folder" size={22} />
      <span className={css.names}>
        <span className={css.name}>
          <LongName id={`${id}-name`} name={nameOf(target)} folder />
        </span>
        <Problem id={`${id}-problem`} code={problem} />
      </span>
      {parent !== null && (
        <span className={css.place} style={{ "--length": widthOf(parent) }}>
          <PathLine path={parent} />
        </span>
      )}
      {isNew && (
        <span id={`${id}-new`} className={css.new}>
          <TagLabel color="blue">{t("mcp.newFolder")}</TagLabel>
        </span>
      )}
      {count !== undefined && <span className={css.count}>{t("mcp.itemCount", { count })}</span>}
    </Row>
  );
});

interface ItemProps {
  change: ProposedChange;
  on: boolean;
  problem: string | undefined;
  stop: boolean;
  onStop: (key: string) => void;
  onPress: Press;
}
const stateOf = ({ on, problem }: ItemProps) => (problem ? "never" : on ? "all" : "none");

const MoveRow = memo(function MoveRow(props: ItemProps) {
  const { change, on, problem, stop, onStop, onPress } = props;
  const id = useId();
  const { path, kind } = change;
  const parent = parentOf(path) ?? path;
  return (
    <Row className={css.item} off={!on}>
      <Box
        row={change}
        state={stateOf(props)}
        details={path}
        labelledBy={`${id}-name`}
        describedBy={`${id}-path ${id}-problem`}
        stop={stop}
        onStop={onStop}
        onPress={onPress}
      />
      <span id={`${id}-path`} hidden>
        {path}
      </span>
      <span className={css.glyph}>
        <FileGlyph kind={kind} size={21} />
      </span>
      <span className={css.names}>
        <span className={css.name}>
          <LongName id={`${id}-name`} name={nameOf(path)} folder={kind === "folder"} />
        </span>
        <Problem id={`${id}-problem`} code={problem} />
      </span>
      <span className={css.from} {...tip(parent)}>
        {nameOf(parent)}
      </span>
    </Row>
  );
});

const RenameRow = memo(function RenameRow(props: ItemProps) {
  const { change, on, problem, stop, onStop, onPress } = props;
  const id = useId();
  const { path, kind } = change;
  const name = nameOf(path);
  const newName = change.change.kind === "rename" ? change.change.newName : name;
  const isFolder = kind === "folder";
  return (
    <Row className={css.rename} off={!on}>
      <Box
        row={change}
        state={stateOf(props)}
        details={`${path}\n${newName}`}
        labelledBy={`${id}-old ${id}-new`}
        describedBy={`${id}-path ${id}-problem`}
        stop={stop}
        onStop={onStop}
        onPress={onPress}
      />
      <span id={`${id}-path`} hidden>
        {path}
      </span>
      <span id={`${id}-new`} hidden>
        {newName}
      </span>
      <Thumb change={change} />
      <span className={css.old} {...tip(path)}>
        <LongName id={`${id}-old`} name={name} folder={isFolder} />
      </span>
      <ArrowRight className={css.arrow} size={14} aria-hidden />
      <span className={css.names}>
        <span className={css.name}>
          {/* Without a tick it keeps the name that it has. */}
          <LongName name={on ? newName : name} folder={isFolder} />
        </span>
        <Problem id={`${id}-problem`} code={problem} />
      </span>
    </Row>
  );
});
