import { firstField, IconButton, keepTabInside, openOnTop, ScrollArea } from "@goodfiles/kit";
import { ArrowLeft, X } from "@phosphor-icons/react";
import {
  type ComponentType,
  type KeyboardEvent,
  type RefObject,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { flushSync } from "react-dom";
import { shortcutOf } from "../../core/commands";
import { useText } from "../../core/environment";
import { Navigation } from "./navigation";
import { isRecording } from "./recording";
import {
  closeSettings,
  closeSubpage,
  PANEL,
  sectionTitle,
  setQuery,
  useSettingsWindow,
} from "./store";
import css from "./window.module.css";

export function SettingsWindow() {
  const { t } = useText();
  const open = useSettingsWindow((state) => state.open);
  // The content stays while the window fades out.
  const [drawn, setDrawn] = useState(open);
  if (open && !drawn) setDrawn(true);
  const dialog = useRef<HTMLDialogElement>(null);
  const pressedOutside = useRef(false);

  useLayoutEffect(() => {
    const element = dialog.current;
    if (!element || !open) return;
    const close = openOnTop(element);
    element
      .querySelector<HTMLElement>("[role='tab'][aria-selected='true']")
      ?.focus({ preventScroll: true });
    return close;
  }, [open]);
  useLayoutEffect(() => {
    if (open) return;
    const fading = dialog.current?.getAnimations().map((animation) => animation.finished) ?? [];
    void Promise.allSettled(fading).then(
      () => useSettingsWindow.getState().open || setDrawn(false),
    );
  }, [open]);
  // After the effect above: a window that is not open yet cannot give the keyboard away.
  useTarget();

  const onKeyDown = (event: KeyboardEvent<HTMLDialogElement>) => {
    if (event.defaultPrevented || event.nativeEvent.isComposing) return;
    // One that is open above this has its own keys.
    if ((event.target as Element).closest("dialog") !== event.currentTarget) return;
    const search = event.currentTarget.querySelector("[data-search]");
    const input = search?.querySelector("input");
    if (event.key === "Escape") {
      const { query } = useSettingsWindow.getState();
      // One press closes one thing, and the search goes before the window.
      if (event.repeat || query) event.preventDefault();
      if (event.repeat || !query) return;
      setQuery("");
      // The button that clears the search goes with the text.
      if (search?.contains(document.activeElement)) input?.focus();
    } else if (shortcutOf(event.nativeEvent) === "Ctrl+F") {
      event.preventDefault();
      if (isRecording()) return;
      input?.focus();
      input?.select();
    } else if (
      shortcutOf(event.nativeEvent) === "Alt+Left" &&
      useSettingsWindow.getState().subpage
    ) {
      event.preventDefault();
      goBack();
    } else keepTabInside(event);
  };
  const outside = (event: { target: unknown; currentTarget: unknown }) =>
    event.target === event.currentTarget;
  return (
    <dialog
      ref={dialog}
      className={css.window}
      aria-label={t("settings.title")}
      // Requests of other applications can open above it, see features/mcp/request-host.tsx.
      data-below-requests
      onClose={(event) => outside(event) && closeSettings()}
      onKeyDown={onKeyDown}
      // A press that starts inside, such as one that marks text, does not close it.
      onPointerDown={(event) => {
        pressedOutside.current = outside(event);
      }}
      onClick={(event) => outside(event) && pressedOutside.current && closeSettings()}
    >
      {drawn && (
        <>
          <Navigation />
          <Page />
        </>
      )}
    </dialog>
  );
}

/** Back to the page, as it was left. */
function goBack(): void {
  const from = useSettingsWindow.getState().subpage?.from;
  // What had the keyboard can take it only once it is on screen again.
  flushSync(closeSubpage);
  from?.focus({ preventScroll: true });
}

function Page() {
  const { t } = useText();
  const section = useSettingsWindow((state) => state.section);
  const Section = useSettingsWindow((state) => section && state.pages[section]);
  const subpage = useSettingsWindow((state) => state.subpage);
  const header = useRef<HTMLElement>(null);
  useLayoutEffect(() => {
    // What opened it is out of sight now.
    if (subpage) header.current?.querySelector("button")?.focus({ preventScroll: true });
  }, [subpage]);
  if (!section) return null;
  return (
    <div className={css.page}>
      <header ref={header} className={css.header}>
        {subpage && (
          <IconButton icon={ArrowLeft} label={t("settings.back")} size={16} onClick={goBack} />
        )}
        <h2 id={`${PANEL}-title`} className={css.title}>
          {t(subpage?.title ?? sectionTitle(section))}
        </h2>
        <IconButton icon={X} label={t("settings.close")} size={16} onClick={closeSettings} />
      </header>
      <div id={PANEL} role="tabpanel" aria-labelledby={`${PANEL}-title`} className={css.panel}>
        {/* Stays below the other one, where it was scrolled to. */}
        <Content key={section} Shown={Section || undefined} hidden={subpage !== null} />
        {subpage && <Content Shown={subpage.Page} />}
      </div>
    </div>
  );
}

function Content({ Shown, hidden }: { Shown: ComponentType | undefined; hidden?: boolean }) {
  const scroller = useRef<HTMLDivElement>(null);
  const end = useRef<HTMLDivElement>(null);
  const more = useMoreBelow(scroller, end);
  // Not drawn again when the end comes into sight.
  const page = useMemo(() => Shown && <Shown />, [Shown]);
  return (
    <div className={css.view} data-more={more || undefined} hidden={hidden}>
      <ScrollArea scroller={scroller} className={css.content}>
        {page}
        <div ref={end} className={css.end} />
      </ScrollArea>
    </div>
  );
}

/** Whether the end of the content is still out of sight. */
function useMoreBelow(
  scroller: RefObject<HTMLElement | null>,
  end: RefObject<HTMLElement | null>,
): boolean {
  const [more, setMore] = useState(false);
  useEffect(() => {
    if (!end.current) return;
    const observer = new IntersectionObserver(
      ([entry]) => setMore(entry?.isIntersecting === false),
      { root: scroller.current },
    );
    observer.observe(end.current);
    return () => observer.disconnect();
  }, [scroller, end]);
  return more;
}

/** Shows the setting that was asked for, and marks it until the next press. */
function useTarget(): void {
  const target = useSettingsWindow((state) => state.target);
  useLayoutEffect(() => {
    const panel = document.getElementById(PANEL);
    if (!target || !panel) return;
    let element: HTMLElement | null = null;
    const show = () => {
      element = document.getElementById(target.id);
      if (!element) return;
      waiting.disconnect();
      if (element === panel) panel.querySelector("[data-scroll-area]")?.scrollTo(0, 0);
      else {
        element.scrollIntoView({ block: "center" });
        element.dataset.found = "";
      }
      // The title of a group leads to the first of its settings.
      const field = firstField(element) ?? firstField(element.closest("section") ?? panel);
      // Where nothing can be changed, it is the text that is read out.
      if (!field) element.tabIndex = -1;
      (field ?? element).focus({ preventScroll: true });
    };
    // A page may have to ask for something before it can draw its rows.
    const waiting = new MutationObserver(show);
    waiting.observe(panel, { childList: true, subtree: true });
    show();
    const stop = new AbortController();
    const leave = () => {
      waiting.disconnect();
      stop.abort();
      delete element?.dataset.found;
    };
    const options = { capture: true, passive: true, signal: stop.signal };
    addEventListener("pointerdown", leave, options);
    addEventListener("keydown", leave, options);
    return leave;
  }, [target]);
}
