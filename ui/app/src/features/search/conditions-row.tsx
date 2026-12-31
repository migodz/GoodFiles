import {
  Chip,
  MenuButton,
  type MenuEntry,
  Popover,
  TagDot,
  type Trigger,
  tip,
} from "@goodfiles/kit";
import {
  CalendarBlank,
  File,
  FolderSimple,
  type Icon,
  Tag as TagIcon,
} from "@phosphor-icons/react";
import { type FocusEvent, type KeyboardEvent, useEffect, useRef, useState } from "react";
import { call } from "../../core/bridge";
import { useText } from "../../core/environment";
import { usesKeyboard } from "../../core/focus";
import { locationAt, useLocations } from "../../core/locations";
import { folderName, placeOf, useActiveTab } from "../../core/navigation";
import { showError } from "../../core/notice";
import { now } from "../../core/params";
import { type Conditions, daysOf, isSet, noConditions, PERIODS, TYPES } from "./conditions";
import css from "./conditions-row.module.css";
import { Days } from "./days";
import { followTags, useTags } from "./tags";

/** A condition, `opened` for the choices of one, `null` for neither. */
export type Focused = keyof Conditions | "opened" | null;

interface Props {
  conditions: Conditions;
  onChange: (change: Partial<Conditions>) => void;
  /** What has the keyboard now. */
  onFocused?: (focused: Focused) => void;
  /** The choices were opened with a press and are closed, so the keyboard belongs elsewhere. */
  onLeft?: (() => void) | undefined;
}

/** One stop for Tab. The arrow keys go from one to the next, and Delete removes one. */
export function ConditionsRow({ conditions, onChange, onFocused, onLeft }: Props) {
  const { t } = useText();
  const hasTags = useTags(({ tags }) => tags.length > 0) || conditions.tags.length > 0;
  const [at, setAt] = useState(0);
  const row = useRef<HTMLDivElement>(null);
  /** Whether a condition had the keyboard before its choices, and whether they have it now. */
  const keyboard = useRef({ own: false, opened: false });
  useEffect(followTags, []);

  const chips = () => [...(row.current?.querySelectorAll<HTMLElement>("[data-condition]") ?? [])];
  const onKeyDown = (event: KeyboardEvent) => {
    const steps: Record<string, number> = { ArrowLeft: -1, ArrowRight: 1 };
    const by = steps[event.key];
    const all = chips();
    const from = all.indexOf(event.target as HTMLElement);
    if (from < 0 || event.ctrlKey || event.altKey || event.shiftKey) return;
    if (by) all.at((from + by) % all.length)?.focus();
    else if (event.key === "Delete" && !event.repeat) {
      const id = all[from]?.dataset.condition as keyof Conditions;
      if (isSet(conditions, id)) onChange({ [id]: noConditions[id] });
    } else return;
    event.preventDefault();
  };
  const onFocus = ({ target }: FocusEvent<HTMLElement>) => {
    const id = target.dataset.condition as keyof Conditions | undefined;
    const { own, opened } = keyboard.current;
    onFocused?.(id ?? "opened");
    keyboard.current = id ? { own: own || !opened, opened: false } : { own, opened: true };
    if (id && opened && !own) onLeft?.();
  };
  const onBlur = ({ relatedTarget }: FocusEvent) => {
    onFocused?.(null);
    const leaves = relatedTarget && !relatedTarget.closest("[data-condition], [popover]");
    if (leaves) keyboard.current = { own: false, opened: false };
  };
  const place = (index: number) => ({
    onLeft,
    // Without tags there is one chip less.
    tabIndex: index === Math.min(at, hasTags ? 3 : 2) ? 0 : -1,
    onFocus: () => setAt(index),
  });
  return (
    <div
      ref={row}
      role="toolbar"
      aria-label={t("search.conditions")}
      className={css.row}
      onKeyDown={onKeyDown}
      onFocus={onFocus}
      onBlur={onBlur}
      // What opens has the keyboard now, and not what surrounds the row.
      onClick={(event) => event.stopPropagation()}
    >
      <Within value={conditions.within} onChange={onChange} {...place(0)} />
      <Types value={conditions.types} onChange={onChange} {...place(1)} />
      <Modified value={conditions.modified} onChange={onChange} {...place(2)} />
      {hasTags && <Tags value={conditions.tags} onChange={onChange} {...place(3)} />}
    </div>
  );
}

interface Place extends Pick<Props, "onLeft"> {
  tabIndex: number;
  onFocus: () => void;
}

interface ConditionProps extends Place {
  id: keyof Conditions;
  icon: Icon;
  /** What it is about. */
  name: string;
  /** What was chosen. */
  value: string | null;
  /** Shown when nothing was chosen, instead of the name. */
  otherwise?: string;
  /** What the value leaves out, for its tooltip. Otherwise the value, when it is cut off. */
  detail?: string | null;
  entries: readonly MenuEntry[];
  onChange: Props["onChange"];
}

/** As far as the cross is wide: whoever moves on with the button down no longer wants it. */
const AWAY = 24;

function Condition(props: ConditionProps) {
  const { id, icon: Glyph, name, value, otherwise = name, detail, ...more } = props;
  const { entries, onChange, onLeft, ...place } = more;
  const { t } = useText();
  const shown = value ?? otherwise;
  const pressed = useRef({ x: 0, y: 0 });
  return (
    <MenuButton label={name} entries={entries} align="start">
      {(trigger: Trigger) => (
        <span className={css.condition} data-id={id} data-set={value !== null || undefined}>
          <Chip
            kind="filter"
            selected={value !== null}
            data-condition={id}
            aria-label={
              shown === name ? undefined : t("search.conditionIs", { name, value: shown })
            }
            aria-keyshortcuts={value === null ? undefined : "Delete"}
            {...(detail ? tip(detail) : tip(value ?? undefined, { cut: true }))}
            {...place}
            {...trigger}
          >
            <Glyph size={15} aria-hidden />
            <span className={css.value}>{shown}</span>
          </Chip>
          {value !== null && (
            // Over the cross of the chip. With the keyboard, Delete does the same.
            // biome-ignore lint/a11y/noStaticElementInteractions: see above
            // biome-ignore lint/a11y/useKeyWithClickEvents: see above
            <span
              className={css.cross}
              // Not over the first choice.
              {...tip(trigger["aria-expanded"] ? undefined : t("search.removeCondition"))}
              onMouseDown={(event) => event.preventDefault()}
              // The press also closes the days. That can make the chip longer and move the cross.
              onPointerDown={({ currentTarget, pointerId, clientX: x, clientY: y }) => {
                pressed.current = { x, y };
                currentTarget.setPointerCapture(pointerId);
              }}
              onClick={({ clientX, clientY }) => {
                const { x, y } = pressed.current;
                if (Math.hypot(clientX - x, clientY - y) > AWAY) return;
                onChange({ [id]: noConditions[id] });
                onLeft?.();
              }}
            />
          )}
        </span>
      )}
    </MenuButton>
  );
}

/** The first one by name, and how many more there are. */
function useSeveral() {
  const { t } = useText();
  return ([first, ...others]: readonly string[]): string | null => {
    if (first === undefined) return null;
    return others.length === 0
      ? first
      : t("search.severalChosen", { name: first, more: others.length });
  };
}

type Of<K extends keyof Conditions> = Place & { value: Conditions[K]; onChange: Props["onChange"] };

function Within({ value, onChange, ...place }: Of<"within">) {
  const { t } = useText();
  const locations = useLocations(({ items }) => items);
  const tab = placeOf(useActiveTab());
  const labelOf = (path: string) => locationAt(path, locations)?.label ?? folderName(path);
  const entryOf = (path: string, _: number, all: readonly string[]): MenuEntry => ({
    id: path,
    label: labelOf(path),
    // Folders of the same name are told apart by where they are.
    note:
      all.filter((other) => labelOf(other) === labelOf(path)).length > 1
        ? labelOf(path.slice(0, path.lastIndexOf("\\")))
        : undefined,
    checked: path === value,
    onSelect: () => onChange({ within: path }),
  });
  const isLocation = (path: string) => locationAt(path, locations) !== undefined;
  const folders = [tab.kind === "folder" ? tab.path : null, value].filter(
    (path, index, all) => path !== null && !isLocation(path) && all.indexOf(path) === index,
  ) as string[];
  const choose = async () => {
    try {
      const { path } = await call("shell.pick", {
        kind: "folder",
        suggestedName: null,
        extensions: [],
      });
      if (path) onChange({ within: path });
    } catch (error) {
      showError(error);
    }
  };
  const entries: MenuEntry[] = [
    {
      id: "all",
      label: t("search.scopeAll"),
      checked: value === null,
      onSelect: () => onChange({ within: null }),
    },
    ...folders.map(entryOf),
    "divider",
    ...locations.map(({ path }) => path).map(entryOf),
    ...(locations.length > 0 ? ["divider" as const] : []),
    { id: "choose", label: t("search.scopeChoose"), onSelect: () => void choose() },
  ];
  return (
    <Condition
      id="within"
      icon={FolderSimple}
      name={t("search.scope")}
      value={value && labelOf(value)}
      detail={value}
      otherwise={t("search.scopeAll")}
      entries={entries}
      onChange={onChange}
      {...place}
    />
  );
}

/** With one more, or without it. The order is that of `all`. */
const toggled = <T,>(chosen: readonly T[], one: T, all: readonly T[]): T[] =>
  all.filter((each) => chosen.includes(each) !== (each === one));

function Types({ value, onChange, ...place }: Of<"types">) {
  const { t } = useText();
  const several = useSeveral();
  const nameOf = (type: (typeof TYPES)[number]) => t(`search.type.${type}`);
  return (
    <Condition
      id="types"
      icon={File}
      name={t("search.type")}
      value={several(value.map(nameOf))}
      entries={TYPES.map((type) => ({
        id: type,
        label: nameOf(type),
        several: "box",
        checked: value.includes(type),
        onSelect: () => onChange({ types: toggled(value, type, TYPES) }),
      }))}
      onChange={onChange}
      {...place}
    />
  );
}

function Tags({ value, onChange, ...place }: Of<"tags">) {
  const { t } = useText();
  const several = useSeveral();
  const tags = useTags((state) => state.tags);
  const ids = tags.map(({ id }) => id);
  const names = tags.filter(({ id }) => value.includes(id)).map(({ name }) => name);
  return (
    <Condition
      id="tags"
      icon={TagIcon}
      name={t("search.tags")}
      value={several(names)}
      entries={tags.map(({ id, name, color }) => ({
        id,
        label: name,
        icon: <TagDot color={color} />,
        several: "tick",
        checked: value.includes(id),
        onSelect: () => onChange({ tags: toggled(value, id, ids) }),
      }))}
      onChange={onChange}
      {...place}
    />
  );
}

function Modified({ value, onChange, ...place }: Of<"modified">) {
  const { t, day } = useText();
  /** Where the days are set, beside the chip. */
  const [days, setDays] = useState<{ anchor: Element; byKey: boolean; time: number } | null>(null);
  const box = useRef<HTMLSpanElement>(null);
  const between = typeof value === "object" ? value : null;
  const text = () => {
    if (typeof value === "string") return t(`search.modified.${value}`);
    const { from, to } = daysOf(value);
    const today = now();
    // The end of a year that is not named could be taken for one in the year of the start.
    const hasYears = [from, to].some((date) => date && date.getFullYear() !== today.getFullYear());
    const dayText = (date: Date) => day(date, hasYears);
    if (from && to) {
      return from.getTime() === to.getTime()
        ? dayText(from)
        : t("search.modified.between", { from: dayText(from), to: dayText(to) });
    }
    if (from) {
      const key = from > today ? "search.modified.starting" : "search.modified.since";
      return t(key, { day: dayText(from) });
    }
    return to && t("search.modified.until", { day: dayText(to) });
  };
  const askDays = () => {
    const anchor = box.current?.querySelector("[data-condition]");
    // Those opened before may still be fading out.
    if (anchor) setDays({ anchor, byKey: usesKeyboard(), time: performance.now() });
  };
  const entries: MenuEntry[] = [
    ...PERIODS.map((period) => ({
      id: period,
      label: t(`search.modified.${period}`),
      checked: value === period,
      onSelect: () => onChange({ modified: period }),
    })),
    "divider",
    {
      id: "custom",
      label: t("search.modified.custom"),
      checked: typeof value === "object" && text() !== null,
      onSelect: askDays,
    },
  ];
  return (
    <span ref={box} className={css.anchor}>
      <Condition
        id="modified"
        icon={CalendarBlank}
        name={t("search.modified")}
        value={text()}
        entries={entries}
        onChange={onChange}
        {...place}
      />
      {days && (
        <Popover
          label={t("search.modified")}
          align="start"
          width={312}
          key={days.time}
          anchor={days.anchor}
          byKey={days.byKey}
          onClose={() => setDays(null)}
        >
          {(close) => (
            <Days
              value={between ?? { from: "", to: "" }}
              onChange={(modified) => onChange({ modified })}
              onDone={close}
            />
          )}
        </Popover>
      )}
    </span>
  );
}
