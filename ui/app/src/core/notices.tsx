import {
  Button,
  firstField,
  giveBack,
  IconButton,
  Keys,
  keepTabInside,
  ProgressBar,
  play,
  tip,
  watchTopDialog,
} from "@goodfiles/kit";
import { CheckCircle, Info, WarningCircle, X } from "@phosphor-icons/react";
import {
  type KeyboardEvent,
  type RefObject,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { createPortal } from "react-dom";
import { useText } from "./environment";
import { focusPage } from "./focus";
import {
  closeNotice,
  dismissNotice,
  dropNotice,
  type ShownNotice,
  showError,
  useNotices,
} from "./notice";
import css from "./notices.module.css";

type Box = RefObject<HTMLDivElement | null>;

const STAYS_MS: Partial<Record<ShownNotice["kind"], number>> = { success: 6000, info: 3000 };

export function Notices() {
  const { t } = useText();
  const { notices: all } = useNotices();
  const notices = useMemo(() => all.filter((each) => !each.waiting), [all]);
  const box = useRef<HTMLDivElement>(null);
  const { host, dialog } = useHost(box);
  const any = notices.length > 0;
  const newest = notices.at(-1)?.id;
  // Above everything that was opened before, such as a menu.
  // biome-ignore lint/correctness/useExhaustiveDependencies: runs when another one appears
  useLayoutEffect(() => raise(box.current), [newest]);
  usePlace(box, dialog, any);
  useMoves(box);
  useTimes(notices, useHeld(box, notices));

  /** What had the keyboard before it came to the notices. */
  const before = useRef<Element | null>(null);
  const returnKeyboard = useCallback(() => {
    if (!box.current?.contains(document.activeElement)) return;
    const around = box.current.closest("dialog");
    const to = before.current;
    const there = to instanceof HTMLElement && to.isConnected && to.checkVisibility();
    if (there && to.closest("dialog") === around) giveBack(to);
    else if (around) firstField(around)?.focus({ preventScroll: true });
    else focusPage();
  }, []);

  const onKeyDown = (event: KeyboardEvent<HTMLElement>) => {
    // The dialog around them does not get their keys, because they are not a part of it.
    const around = box.current?.closest("dialog");
    if (around) keepTabInside(event, around);
  };
  return createPortal(
    <div
      ref={box}
      popover="manual"
      role="log"
      aria-label={t("notice.area")}
      data-area={any ? "notices" : undefined}
      className={css.notices}
      // A press on the text leaves the keyboard where it is, for example in the command bar.
      onMouseDown={(event) => {
        if (!(event.target as Element).closest("button")) event.preventDefault();
      }}
      onKeyDown={onKeyDown}
      onFocus={({ relatedTarget }) => {
        if (!box.current?.contains(relatedTarget)) before.current = relatedTarget;
      }}
    >
      {notices.map((notice) => (
        <Item key={notice.id} notice={notice} returnKeyboard={returnKeyboard} />
      ))}
    </div>,
    host,
  );
}

function raise(element: HTMLElement | null): void {
  if (!element?.isConnected || element.contains(document.activeElement)) return;
  element.hidePopover();
  element.showPopover();
}

/**
 * Nothing outside an open dialog answers to the mouse, so what holds them moves into it, and out
 * again. They stay the same elements: their time goes on, and the keyboard finds its way back.
 */
function useHost(box: Box) {
  const [host] = useState(() => document.createElement("div"));
  const [dialog, setDialog] = useState<HTMLDialogElement | null>(null);
  useLayoutEffect(() => {
    const stop = watchTopDialog((top) => {
      const parent = top ?? document.body;
      if (host.parentElement !== parent) parent.append(host);
      // Above a dialog that was shown again, too.
      box.current?.hidePopover();
      box.current?.showPopover();
      setDialog(top);
    });
    return () => {
      stop();
      host.remove();
    };
  }, [host, box]);
  return { host, dialog };
}

/** How far it is from its place at the moment, because it is still moving. */
function shiftOf(element: Element): { x: number; y: number } {
  const [x = 0, y = 0] = getComputedStyle(element).translate.split(" ").map(Number.parseFloat);
  return { x: x || 0, y: y || 0 };
}

/** The smallest distance to the edge of the window, as in the style sheet. */
const EDGE = 12;

/**
 * Puts them in the middle of the content, or of the window while a dialog is open, and keeps
 * them off the buttons of that dialog.
 */
function usePlace(box: Box, dialog: HTMLDialogElement | null, any: boolean): void {
  useLayoutEffect(() => {
    const element = box.current;
    // Without them nothing is measured.
    if (!element || !any) return;
    const content = dialog ? null : document.querySelector("[data-content]");
    const footer = dialog?.querySelector<HTMLElement>("[data-footer]");
    let last: { middle: number; room: number } | undefined;
    const place = () => {
      const { left, width } = content?.getBoundingClientRect() ?? { left: 0, width: innerWidth };
      const middle = left + width / 2;
      element.style.setProperty("--middle", `${middle}px`);
      let raised = "";
      if (dialog && footer) {
        // The dialog stands in the middle, and may still grow into view.
        const top = Math.floor((innerHeight - dialog.offsetHeight) / 2) + footer.offsetTop;
        const reached = innerHeight - EDGE - element.offsetHeight;
        if (reached < top + footer.offsetHeight) raised = `${innerHeight - top}px`;
      }
      element.style.setProperty("--raised", raised);
      // Together with the page, which slides when the sidebar comes or goes.
      if (last && last.middle !== middle && last.room === innerWidth) {
        play(element, { translate: `${last.middle - middle + shiftOf(element).x}px 0` });
      }
      last = { middle, room: innerWidth };
    };
    place();
    const observer = new ResizeObserver(place);
    for (const each of [element, content, dialog]) if (each) observer.observe(each);
    addEventListener("resize", place);
    return () => {
      observer.disconnect();
      removeEventListener("resize", place);
    };
  }, [box, dialog, any]);
}

/** The others move to their new places when one comes or goes. */
function useMoves(box: Box): void {
  const before = useRef(new Map<Element, number>());
  useLayoutEffect(() => {
    const now = new Map<Element, number>();
    for (const each of box.current?.children ?? []) {
      const top = (each as HTMLElement).offsetTop - (box.current?.offsetHeight ?? 0);
      now.set(each, top);
      const from = before.current.get(each);
      if (from === undefined || from === top) continue;
      play(each, { translate: `0 ${from - top + shiftOf(each).y}px` });
    }
    before.current = now;
  });
}

/** Whether the mouse or the keyboard is on them, by what is true now: an element that goes away
 * does not tell that it was left. */
function useHeld(box: Box, notices: readonly ShownNotice[]): boolean {
  const [held, setHeld] = useState(false);
  const pointed = useRef<Element | null>(null);
  const look = useCallback(() => {
    const isHere = (element: Element | null) =>
      element?.closest("[data-leaving]") === null && box.current?.contains(element) === true;
    const at = document.activeElement;
    setHeld(isHere(pointed.current) || (isHere(at) && at?.matches(":focus-visible") === true));
  }, [box]);
  const any = notices.length > 0;
  useEffect(() => {
    if (!any) return;
    const over = ({ target }: Event) => {
      pointed.current = target as Element;
      look();
    };
    const out = ({ relatedTarget }: PointerEvent) => {
      if (relatedTarget) return;
      pointed.current = null;
      look();
    };
    const options = { capture: true, passive: true };
    addEventListener("pointerover", over, options);
    addEventListener("pointerout", out, options);
    addEventListener("focusin", look, options);
    addEventListener("focusout", look, options);
    return () => {
      removeEventListener("pointerover", over, options);
      removeEventListener("pointerout", out, options);
      removeEventListener("focusin", look, options);
      removeEventListener("focusout", look, options);
      pointed.current = null;
    };
  }, [any, look]);
  // biome-ignore lint/correctness/useExhaustiveDependencies: runs when one of them goes
  useEffect(look, [look, notices]);
  return held;
}

/** Closes each one after its time. While they are held, the rest of the time waits. */
function useTimes(notices: readonly ShownNotice[], held: boolean): void {
  /** Milliseconds, for each version. */
  const left = useRef(new Map<number, number>());
  useEffect(() => {
    const going = notices.flatMap(({ id, kind, version, leaving }) => {
      const stays = STAYS_MS[kind];
      if (!stays || leaving) return [];
      return [{ id, version, rest: left.current.get(version) ?? stays }];
    });
    left.current = new Map(going.map(({ version, rest }) => [version, rest]));
    if (held) return;
    const start = performance.now();
    const timers = going.map(({ id, rest }) => setTimeout(closeNotice, rest, id));
    return () => {
      const gone = performance.now() - start;
      for (const { version, rest } of going) left.current.set(version, rest - gone);
      for (const timer of timers) clearTimeout(timer);
    };
  }, [notices, held]);
}

function Item({ notice, returnKeyboard }: { notice: ShownNotice; returnKeyboard: () => void }) {
  const { t, percent } = useText();
  const { id, kind, leaving = false, action, onOpen, progress } = notice;
  const item = useRef<HTMLDivElement>(null);

  useLayoutEffect(() => {
    if (item.current) play(item.current, { opacity: 0, translate: "0 12px" });
  }, []);
  useLayoutEffect(() => {
    if (leaving && item.current?.contains(document.activeElement)) returnKeyboard();
  }, [leaving, returnKeyboard]);
  // It may have to wait for room while the keyboard is on it.
  useLayoutEffect(() => returnKeyboard, [returnKeyboard]);
  useEffect(() => {
    if (!leaving) return;
    const fading = item.current?.getAnimations().map((animation) => animation.finished) ?? [];
    void Promise.allSettled(fading).then(() => dropNotice(id));
  }, [leaving, id]);

  /** Before anything else happens, so that a question that follows returns to the right place. */
  const close = (): boolean => {
    if (!dismissNotice(id)) return false;
    returnKeyboard();
    return true;
  };
  const Glyph = { success: CheckCircle, info: notice.icon ?? Info, error: WarningCircle }[
    kind === "progress" ? "info" : kind
  ];
  const working = kind === "progress";
  const text = t(notice.text, notice.values);
  const detail = notice.detail && t(notice.detail, notice.detailValues);
  const line = <span className={css.line}>{text}</span>;
  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: a key for the buttons in it
    <div
      ref={item}
      role={kind === "error" ? "alert" : undefined}
      // Not every step of the work is read out.
      aria-live={working ? "off" : undefined}
      className={css.notice}
      data-kind={kind}
      data-leaving={leaving || undefined}
      inert={leaving}
      onKeyDown={(event) => {
        if (event.key !== "Escape") return;
        event.preventDefault();
        event.stopPropagation();
        if (!event.repeat) close();
      }}
    >
      {!working && <Glyph className={css.icon} size={18} aria-hidden />}
      <div className={css.text} data-lines={detail ? 1 : 2}>
        <span className={css.full} {...tip(text, { cut: true })}>
          {onOpen ? (
            <button type="button" className={css.open} onClick={onOpen}>
              {line}
            </button>
          ) : (
            line
          )}
        </span>
        {detail && (
          <span className={`${css.full} ${css.detail}`} {...tip(detail, { cut: true })}>
            <span className={css.line}>{detail}</span>
          </span>
        )}
      </div>
      {working && typeof progress === "number" && (
        <span className={css.amount}>{percent(progress)}</span>
      )}
      {action && (
        <span className={css.action}>
          {action.shortcut && <Keys shortcut={action.shortcut} />}
          <Button
            variant="ghost"
            onClick={() => {
              if (close()) (async () => action.run())().catch(showError);
            }}
          >
            {t(action.text)}
          </Button>
        </span>
      )}
      {kind === "error" && (
        <IconButton icon={X} label={t("notice.close")} size={13} onClick={close} />
      )}
      {working && (
        <span className={css.progress}>
          <ProgressBar value={progress ?? null} label={text} />
        </span>
      )}
    </div>
  );
}
