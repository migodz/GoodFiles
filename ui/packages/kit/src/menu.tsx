import tokens from "@goodfiles/tokens/tokens.json";
import {
  CaretRight,
  Check,
  CheckSquare,
  type Icon,
  Minus,
  MinusSquare,
  Square,
} from "@phosphor-icons/react";
import {
  isValidElement,
  type KeyboardEvent,
  type PointerEvent,
  type ReactElement,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { describe } from "./available";
import { type Anchor, keepInside, keepPresses, placeAt, useFloating } from "./floating";
import floating from "./floating.module.css";
import { startsWith } from "./initials";
import { keysText } from "./keys";
import { hasMoved, isHeld, lastInput } from "./last-input";
import css from "./menu.module.css";
import { firstField } from "./tab-order";
import { showTip } from "./tooltip";

export interface MenuAction {
  /** Unique in its menu. */
  id: string;
  label: string;
  /** Or anything of that size, such as the colour of a tag. */
  icon?: Icon | ReactElement | undefined;
  /** For example `Ctrl+Shift+N`. It is only shown. */
  shortcut?: string | undefined;
  /** Stands where a shortcut would, for example how many there are. */
  note?: string | undefined;
  /** 1 to 9: the key chooses the entry. It is shown until the entry is the chosen one. */
  digit?: number | undefined;
  /** The chosen one of several, with a tick on the right. */
  checked?: boolean | "mixed" | undefined;
  /**
   * Any number of them can be on, and the menu stays open. `box` draws a box on the left, `tick`
   * leaves the place to an icon.
   */
  several?: "box" | "tick" | undefined;
  disabled?: boolean | undefined;
  /** Why it is not available. */
  reason?: string | undefined;
  danger?: boolean | undefined;
  /** Another menu beside this one. Its entries can come later. */
  items?: readonly MenuEntry[] | undefined;
  /** Controls of its own beside this menu instead of entries. They handle their keys themselves. */
  panel?: ((props: MenuPanelProps) => ReactElement) | undefined;
  onOpen?: (() => void) | undefined;
  onSelect?: (() => void) | undefined;
}

export interface MenuPanelProps {
  /** Gives the keyboard back to the entry. */
  onBack: () => void;
  /** Closes the whole menu. */
  onClose: () => void;
}

export type MenuEntry = MenuAction | { heading: string } | "divider";

const isAction = (entry: MenuEntry): entry is MenuAction =>
  typeof entry === "object" && "id" in entry;

/** One open menu. `id` is the entry that it belongs to. */
interface Level {
  id: string;
  active: string | null;
  /** The keyboard is in it, also while it has no entries yet. */
  entered?: boolean;
}

const NO_ENTRIES: readonly MenuEntry[] = [];
const leadsOn = (action: MenuAction): boolean => Boolean(action.items || action.panel);

export interface MenuProps {
  /** Read out when the menu opens. */
  label: string;
  entries: readonly MenuEntry[];
  /**
   * A point for the menu of the right mouse button. With another object the menu opens again,
   * so keep it in a state instead of writing it down where the menu is rendered.
   */
  anchor: Anchor;
  align?: "start" | "end";
  /** Where the keyboard starts. Otherwise at the first entry, if a key opened the menu. */
  start?: "first" | "chosen" | undefined;
  /** Whether a key opened it. Then a ring shows where the keyboard is. Else the last input says so. */
  byKey?: boolean;
  /** A list to choose a value from, instead of actions. */
  list?: boolean;
  onClose: () => void;
}

/** Between the edge of a menu and its entries. */
const PADDING = 6;
const SUBMENU_MS = Number.parseInt(tokens.delay.submenu, 10);
/** Letters typed in quick succession belong together. */
const TYPING_MS = 700;

let opened = 0;
const numbers = new WeakMap<Anchor, number>();

export function Menu(props: MenuProps) {
  // While the menu of one right-click fades out, the next one opens another.
  const number = numbers.get(props.anchor) ?? ++opened;
  numbers.set(props.anchor, number);
  return <OpenMenu key={number} {...props} />;
}

function OpenMenu(props: MenuProps) {
  const { label, entries, anchor, align = "start", list = false, onClose } = props;
  const [byKey, setByKey] = useState(props.byKey ?? lastInput.byKey);
  const start = props.start ?? (byKey ? "first" : undefined);
  const root = useRef<HTMLDivElement>(null);
  const base = useId();
  const point = !(anchor instanceof Element);
  const close = useFloating(
    root,
    anchor,
    point ? { side: "point" } : { side: "below", align, gap: 6 },
    onClose,
  );
  const [levels, setLevels] = useState<readonly Level[]>(() => {
    const actions = entries.filter(isAction);
    const chosen = start === "chosen" && actions.find((action) => action.checked);
    return [{ id: "", active: (chosen || (start && actions[0]) || null)?.id ?? null }];
  });
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const pointer = useRef<{ x: number; y: number; over: string | null }>({ x: 0, y: 0, over: null });
  /**
   * Where the pointer was when the last menu opened, and how deep that is. It can cover the
   * pointer, which then has to be moved before it marks or chooses something in it.
   */
  const rest = useRef({ depth: 0, x: lastInput.x, y: lastInput.y });
  /** Where the pointer was at the last key. Until it is moved, the keyboard keeps its place. */
  const atKey = useRef({ x: lastInput.x, y: lastInput.y });
  const typed = useRef({ text: "", at: 0 });
  useEffect(() => () => clearTimeout(timer.current), []);

  /** The entries of each open menu. Ends where an entry is gone. */
  const shown: (readonly MenuEntry[])[] = [entries];
  for (const { id } of levels.slice(1)) {
    const parent = shown
      .at(-1)
      ?.filter(isAction)
      .find((action) => action.id === id);
    if (!parent || !leadsOn(parent)) break;
    shown.push(parent.items ?? NO_ENTRIES);
  }
  const open = levels.slice(0, shown.length).map((level, depth): Level => {
    const actions = shown[depth]?.filter(isAction) ?? [];
    if (actions.some((action) => action.id === level.active)) return level;
    // The entries came later, or others took the place of the one that the keyboard was at.
    return { ...level, active: (level.entered && actions[0]?.id) || null };
  });
  const idOf = (depth: number, id: string) =>
    [base, ...open.slice(1, depth + 1).map((level) => level.id), id].join("/");
  const find = (depth: number, id: string | null) =>
    shown[depth]?.filter(isAction).find((action) => action.id === id);

  const activate = (depth: number, id: string | null) => {
    const child = open[depth + 1];
    const kept = child?.id === id ? [{ id: child.id, active: null }] : [];
    const own = { id: open[depth]?.id ?? "", active: id, entered: id !== null };
    setLevels([...open.slice(0, depth), own, ...kept]);
  };
  const openItems = (depth: number, action: MenuAction, byKey: boolean) => {
    if (open[depth + 1]?.id !== action.id) action.onOpen?.();
    // Of those before, one may have opened under the pointer too.
    const from = Math.min(rest.current.depth, depth + 1);
    rest.current = { depth: from, x: lastInput.x, y: lastInput.y };
    setLevels([
      ...open.slice(0, depth),
      { id: open[depth]?.id ?? "", active: action.id, entered: true },
      { id: action.id, active: null, entered: byKey },
    ]);
  };
  const enter = (depth: number) => {
    clearTimeout(timer.current);
    setLevels(open.map((level, i) => (i === depth ? { ...level, entered: true } : level)));
  };
  const choose = (depth: number, action: MenuAction, byKey: boolean) => {
    clearTimeout(timer.current);
    if (action.disabled) return;
    if (leadsOn(action)) return openItems(depth, action, byKey);
    if (!action.several) close();
    action.onSelect?.();
  };

  const isMeant = (event: PointerEvent, depth: number): boolean => {
    const { clientX: x, clientY: y } = event;
    if (depth >= rest.current.depth && !hasMoved(rest.current, { x, y })) return false;
    // From now on it is, also back at the same place.
    if (depth >= rest.current.depth) rest.current.depth = Number.POSITIVE_INFINITY;
    return true;
  };

  const takesOver = ({ clientX: x, clientY: y }: PointerEvent): boolean => {
    if (!hasMoved(atKey.current, { x, y })) return false;
    atKey.current = { x: Number.NaN, y: Number.NaN };
    return true;
  };

  /** Whether the pointer is on its way to the menu that is open beside this one. */
  const headsForNext = (event: PointerEvent, depth: number): boolean => {
    const next = root.current?.querySelector(`[data-depth='${depth + 1}']`);
    const box = next?.getBoundingClientRect();
    if (!box) return false;
    const { x, y } = pointer.current;
    const edge = box.left > x ? box.left : box.right;
    const done = (event.clientX - x) / (edge - x);
    if (done <= 0) return false;
    const arrives = y + (event.clientY - y) / done;
    return arrives > box.top - 16 && arrives < box.bottom + 16;
  };
  const onPointerMove = (event: PointerEvent, depth: number, action: MenuAction) => {
    const key = idOf(depth, action.id);
    const toNext = headsForNext(event, depth);
    const moved = pointer.current.over !== key;
    pointer.current = { x: event.clientX, y: event.clientY, over: key };
    const arrive = () => {
      if (open[depth]?.active !== action.id || open[depth + 1]?.active) activate(depth, action.id);
      if (!leadsOn(action) || action.disabled || open[depth + 1]?.id === action.id) return;
      timer.current = setTimeout(() => {
        // The window may have lost the keyboard, which closes it.
        if (root.current?.matches(":popover-open")) openItems(depth, action, false);
      }, SUBMENU_MS);
    };
    if (toNext) {
      // It may still stop here on its way.
      clearTimeout(timer.current);
      timer.current = setTimeout(arrive, SUBMENU_MS);
    } else if (moved || open[depth]?.active !== action.id) {
      clearTimeout(timer.current);
      arrive();
    }
  };
  const onPointerLeave = (event: PointerEvent, depth: number) => {
    if (event.pointerType !== "mouse") return;
    pointer.current.over = null;
    if (!takesOver(event)) return;
    // The entry whose menu is open stays marked.
    if (open.length > depth + 1) return;
    clearTimeout(timer.current);
    activate(depth, null);
  };

  const step = (depth: number, by: number) => {
    const actions = shown[depth]?.filter(isAction) ?? [];
    const at = actions.findIndex((action) => action.id === open[depth]?.active);
    const from = at < 0 && by < 0 ? 0 : at;
    activate(depth, actions.at((from + by) % actions.length)?.id ?? null);
  };
  const type = (depth: number, letter: string) => {
    const now = performance.now();
    const before = now - typed.current.at < TYPING_MS ? typed.current.text : "";
    // The same letter again goes on to the next entry that starts with it.
    const text = before === letter ? letter : before + letter;
    typed.current = { text, at: now };
    const actions = shown[depth]?.filter(isAction) ?? [];
    const at = actions.findIndex((action) => action.id === open[depth]?.active);
    const from = text.length > 1 ? Math.max(at, 0) : at + 1;
    const found = [...actions.slice(from), ...actions.slice(0, from)].find((action) =>
      startsWith(action.label, text),
    );
    if (found) activate(depth, found.id);
  };
  const onKeyDown = (event: KeyboardEvent) => {
    // The page behind gets none of them. Windows still needs those with Alt.
    event.stopPropagation();
    if (event.altKey || isHeld(event.key)) return;
    event.preventDefault();
    if (event.nativeEvent.isComposing) return;
    clearTimeout(timer.current);
    setByKey(true);
    atKey.current = { x: lastInput.x, y: lastInput.y };
    const last = open.length - 1;
    // A menu that the mouse opened has the keyboard only once it is entered.
    const depth = last > 0 && open[last]?.active === null ? last - 1 : last;
    const action = find(depth, open[depth]?.active ?? null);
    switch (event.key) {
      case "ArrowDown":
        return step(depth, 1);
      case "ArrowUp":
        return step(depth, -1);
      case "Home":
        return activate(depth, shown[depth]?.find(isAction)?.id ?? null);
      case "End":
        return activate(depth, shown[depth]?.findLast(isAction)?.id ?? null);
      case "ArrowRight":
        return action && leadsOn(action) && !action.disabled
          ? openItems(depth, action, true)
          : undefined;
      case "ArrowLeft":
        return last > 0 ? setLevels(open.slice(0, last)) : undefined;
      case "Escape":
        if (event.repeat) return;
        return last > 0 ? setLevels(open.slice(0, last)) : close();
      case "Enter":
      case " ":
        return action && !event.repeat ? choose(depth, action, true) : undefined;
      case "Tab":
        return close();
      default: {
        if (event.key.length > 1 || event.ctrlKey || event.metaKey) return;
        // They belong to the menu that shows them, also if the pointer opened it.
        const numbered = shown[last]
          ?.filter(isAction)
          .find((each) => String(each.digit) === event.key);
        if (!numbered) type(depth, event.key);
        else if (!event.repeat) choose(last, numbered, true);
      }
    }
  };

  // The entry that the keyboard is at can be outside a menu that is higher than the window.
  const current = [...open.entries()].findLast(([, level]) => level.active !== null);
  const currentId = current ? idOf(current[0], current[1].active ?? "") : undefined;
  useLayoutEffect(() => {
    const entry = currentId ? document.getElementById(currentId) : null;
    entry?.scrollIntoView({ block: "nearest" });
    // The entry does not have the keyboard itself, so its tooltip has to be asked for.
    if (byKey) showTip(entry ?? root.current);
  }, [currentId, byKey]);

  const levelOf = (depth: number) => (
    <Entries
      entries={shown[depth] ?? []}
      list={list}
      render={(action) => {
        const id = idOf(depth, action.id);
        const chooses = action.checked !== undefined;
        const kind = action.several ? "checkbox" : chooses ? "radio" : "";
        return (
          // biome-ignore lint/a11y/useKeyWithClickEvents: the menu has the keyboard
          // biome-ignore lint/a11y/noStaticElementInteractions: it always has a role
          // biome-ignore lint/a11y/useAriaPropsSupportedByRole: each role gets its own
          <div
            key={action.id}
            id={id}
            role={list ? "option" : `menuitem${kind}`}
            className={css.item}
            data-active={open[depth]?.active === action.id || undefined}
            data-ring={(byKey && id === currentId) || undefined}
            data-danger={action.danger || undefined}
            data-box={action.several === "box" || undefined}
            {...describe(action)}
            aria-checked={!list && chooses ? action.checked : undefined}
            aria-selected={list ? action.checked === true : undefined}
            aria-haspopup={action.panel ? "dialog" : action.items && "menu"}
            aria-expanded={leadsOn(action) ? open[depth + 1]?.id === action.id : undefined}
            aria-keyshortcuts={action.shortcut?.replace("Ctrl", "Control")}
            onPointerMove={(event) =>
              event.pointerType === "mouse" &&
              isMeant(event, depth) &&
              takesOver(event) &&
              onPointerMove(event, depth, action)
            }
            // The press may have begun on the button that opened the menu.
            onPointerUp={(event) =>
              event.pointerType === "mouse" &&
              event.button === 0 &&
              isMeant(event, depth) &&
              choose(depth, action, false)
            }
            // From a finger or a screen reader.
            onClick={(event) => {
              const { pointerType } = event.nativeEvent as globalThis.PointerEvent;
              if (pointerType !== "mouse") choose(depth, action, false);
            }}
          >
            <Content action={action} />
          </div>
        );
      }}
    />
  );

  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: it always has a role
    // biome-ignore lint/a11y/useAriaPropsSupportedByRole: which allows all of them
    <div
      ref={root}
      popover="manual"
      role={list ? "listbox" : "menu"}
      aria-label={label}
      aria-activedescendant={currentId}
      tabIndex={-1}
      className={`${floating.floating} ${css.menu}`}
      data-point={point || undefined}
      style={{ minWidth: list && anchor instanceof HTMLElement ? anchor.offsetWidth : undefined }}
      {...keepPresses}
      onKeyDown={onKeyDown}
      onPointerMove={(event) => {
        event.stopPropagation();
        if (!byKey || !takesOver(event)) return;
        setByKey(false);
        showTip(event.target as Element);
      }}
      onPointerLeave={(event) => onPointerLeave(event, 0)}
      onMouseDown={(event) => {
        event.stopPropagation();
        event.preventDefault();
      }}
      onContextMenu={(event) => {
        event.stopPropagation();
        event.preventDefault();
      }}
    >
      {levelOf(0)}
      {open.slice(1).map((level, index) => {
        const action = find(index, level.id);
        const next = {
          depth: index + 1,
          parent: idOf(index, level.id),
          label: action?.label ?? "",
        };
        if (!action?.panel) {
          return (
            <NextMenu
              key={level.id}
              {...next}
              onPointerEnter={() => clearTimeout(timer.current)}
              onPointerLeave={(event) => onPointerLeave(event, index + 1)}
            >
              {levelOf(index + 1)}
            </NextMenu>
          );
        }
        return (
          <NextMenu
            key={level.id}
            {...next}
            panel
            entered={level.entered}
            onPointerEnter={() => enter(index + 1)}
          >
            {action.panel({
              onBack: () => {
                root.current?.focus({ preventScroll: true });
                setLevels(open.slice(0, index + 1));
              },
              onClose: close,
            })}
          </NextMenu>
        );
      })}
    </div>
  );
}

function Entries(props: {
  entries: readonly MenuEntry[];
  list: boolean;
  render: (action: MenuAction) => ReactElement;
}) {
  const base = useId();
  // What follows a heading belongs to it, up to the next heading or divider.
  const parts: ReactElement[] = [];
  let group: { actions: ReactElement[] } | null = null;
  for (const [index, entry] of props.entries.entries()) {
    if (isAction(entry)) (group?.actions ?? parts).push(props.render(entry));
    else if (entry === "divider") {
      group = null;
      parts.push(<hr key={index} className={css.divider} />);
    } else {
      group = { actions: [] };
      const id = `${base}-${index}`;
      parts.push(
        <div key={index} role="group" aria-labelledby={id}>
          <div id={id} role="presentation" className={css.heading}>
            {entry.heading}
          </div>
          {group.actions}
        </div>,
      );
    }
  }
  return parts;
}

const boxes: Record<string, Icon> = { false: Square, true: CheckSquare, mixed: MinusSquare };

function Content({ action }: { action: MenuAction }) {
  const { icon, shortcut, digit, checked } = action;
  const box = action.several === "box";
  const note = action.note ?? (checked ? undefined : digit);
  const Glyph = box ? boxes[String(checked === undefined ? false : checked)] : icon;
  return (
    <>
      {Glyph && (
        <span className={css.icon} data-on={(box && checked) || undefined}>
          {isValidElement(Glyph) ? (
            Glyph
          ) : (
            <Glyph size={box ? 19 : 17} weight={box && checked ? "fill" : "regular"} aria-hidden />
          )}
        </span>
      )}
      <span className={css.label}>{action.label}</span>
      {(shortcut || note !== undefined) && (
        <span className={css.note} aria-hidden={shortcut ? true : undefined}>
          {shortcut ? keysText(shortcut) : note}
        </span>
      )}
      {checked === true && !box && (
        <Check className={css.tick} size={16} weight="bold" aria-hidden />
      )}
      {checked === "mixed" && !box && <Minus className={css.tick} size={16} aria-hidden />}
      {leadsOn(action) && <CaretRight className={css.caret} size={12} aria-hidden />}
    </>
  );
}

interface NextMenuProps {
  depth: number;
  /** `id` of the entry that it belongs to. */
  parent: string;
  label: string;
  /** Has controls instead of entries. */
  panel?: boolean;
  entered?: boolean | undefined;
  onPointerEnter?: () => void;
  onPointerLeave?: (event: PointerEvent) => void;
  children: ReactElement;
}

const stop = (event: { stopPropagation: () => void }) => event.stopPropagation();

/** Appears and goes at once. */
function NextMenu({ depth, parent, label, panel, entered, children, ...pointer }: NextMenuProps) {
  const ref = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const element = ref.current;
    const entry = document.getElementById(parent);
    if (!element || !entry) return;
    if (!element.matches(":popover-open")) element.showPopover();
    // Its first entry stands beside the entry, and the two menus overlap a little.
    const outer = entry.closest("[popover]")?.getBoundingClientRect();
    if (!outer) return;
    const top = entry.getBoundingClientRect().top - PADDING;
    const box = { left: outer.left, right: outer.right, top, bottom: top };
    placeAt(element, box, { side: "right", gap: -4 });
  });
  useEffect(() => (panel && ref.current ? keepInside(ref.current) : undefined), [panel]);
  useLayoutEffect(() => {
    if (entered && ref.current) firstField(ref.current)?.focus({ preventScroll: true });
  }, [entered]);
  return (
    // biome-ignore lint/a11y/useAriaPropsSupportedByRole: it always has a role
    <div
      ref={ref}
      popover="manual"
      role={panel ? "dialog" : "menu"}
      aria-label={label}
      className={`${floating.floating} ${panel ? css.panel : css.menu} ${css.next}`}
      data-depth={depth}
      // A press puts the keyboard into a field, and the keys are not for the menu.
      {...(panel && { onMouseDown: stop, onKeyDown: stop })}
      {...pointer}
    >
      {children}
    </div>
  );
}
