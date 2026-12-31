import { Button, IconButton, Keys, ProgressBar, play, tip, useTopDialog } from "@goodfiles/kit";
import { CheckCircle, Info, WarningCircle, X } from "@phosphor-icons/react";
import { type RefObject, useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { useText } from "./environment";
import { focusPage } from "./focus";
import { closeNotice, dropNotice, type ShownNotice, showError, useNotices } from "./notice";
import css from "./notices.module.css";

const STAYS_MS: Partial<Record<ShownNotice["kind"], number>> = { success: 6000, info: 3000 };

/** Nothing outside an open dialog answers to the mouse, so they are drawn inside it. */
export function Notices() {
  const dialog = useTopDialog();
  return createPortal(<List />, dialog ?? document.body);
}

function List() {
  const { t } = useText();
  const { notices } = useNotices();
  const box = useRef<HTMLDivElement>(null);
  const [held, setHeld] = useState(false);
  const newest = notices.at(-1)?.id;
  // Above everything that was opened before, such as a menu or the dialog itself.
  // biome-ignore lint/correctness/useExhaustiveDependencies: runs when another one appears
  useLayoutEffect(() => {
    const element = box.current;
    if (!element || element.contains(document.activeElement)) return;
    element.hidePopover();
    element.showPopover();
  }, [newest]);
  useMoves(box);
  return (
    <div
      ref={box}
      popover="manual"
      role="log"
      aria-label={t("notice.area")}
      data-area={notices.length > 0 ? "notices" : undefined}
      className={css.notices}
      onPointerEnter={() => setHeld(true)}
      onPointerLeave={() => setHeld(false)}
      onFocus={(event) => event.target.matches(":focus-visible") && setHeld(true)}
      onBlur={() => setHeld(false)}
    >
      {notices.map((notice) => (
        <Item key={notice.id} notice={notice} held={held} />
      ))}
    </div>
  );
}

/** The others move to their new places when one comes or goes. */
function useMoves(box: RefObject<HTMLElement | null>) {
  const before = useRef(new Map<Element, number>());
  useLayoutEffect(() => {
    const now = new Map<Element, number>();
    for (const each of box.current?.children ?? []) {
      const top = (each as HTMLElement).offsetTop - (box.current?.offsetHeight ?? 0);
      now.set(each, top);
      const from = before.current.get(each);
      if (from !== undefined && from !== top) play(each, { translate: `0 ${from - top}px` });
    }
    before.current = now;
  });
}

function Item({ notice, held }: { notice: ShownNotice; held: boolean }) {
  const { t, percent } = useText();
  const { id, kind, version, since, leaving, action, onOpen, progress } = notice;
  const item = useRef<HTMLDivElement>(null);

  useLayoutEffect(() => {
    // Not again when a dialog opens or closes, which draws it in another place.
    const appears = performance.now() - since < 100;
    if (item.current && appears) play(item.current, { opacity: 0, translate: "0 12px" });
  }, [since]);
  // biome-ignore lint/correctness/useExhaustiveDependencies: a new version starts the time again
  useEffect(() => {
    const stays = STAYS_MS[kind];
    if (!stays || held || leaving) return;
    const timer = setTimeout(closeNotice, stays, id);
    return () => clearTimeout(timer);
  }, [version, held, leaving]);
  useEffect(() => {
    if (!leaving) return;
    const fading = item.current?.getAnimations().map((animation) => animation.finished) ?? [];
    void Promise.allSettled(fading).then(() => dropNotice(id));
  }, [leaving, id]);

  const Glyph = { success: CheckCircle, info: notice.icon ?? Info, error: WarningCircle }[
    kind === "progress" ? "info" : kind
  ];
  const working = kind === "progress";
  const text = t(notice.text, notice.values);
  const detail = notice.detail && t(notice.detail, notice.detailValues);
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
      onKeyDown={(event) => {
        if (event.key !== "Escape" || event.repeat) return;
        event.preventDefault();
        event.stopPropagation();
        closeNotice(id);
      }}
    >
      {!working && <Glyph className={css.icon} size={18} aria-hidden />}
      <div className={css.text}>
        <span className={css.line} {...tip(text, { cut: true })}>
          {onOpen ? (
            <button type="button" className={css.open} onClick={onOpen}>
              {text}
            </button>
          ) : (
            text
          )}
        </span>
        {detail && (
          <span className={css.detail} {...tip(detail, { cut: true })}>
            {detail}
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
              // The button goes, and the keyboard with it.
              if (item.current?.contains(document.activeElement)) focusPage();
              closeNotice(id);
              (async () => action.run())().catch(showError);
            }}
          >
            {t(action.text)}
          </Button>
        </span>
      )}
      {kind === "error" && (
        <IconButton icon={X} label={t("notice.close")} size={13} onClick={() => closeNotice(id)} />
      )}
      {working && (
        <span className={css.progress}>
          <ProgressBar value={progress ?? null} label={text} />
        </span>
      )}
    </div>
  );
}
