import { Button, EmptyState } from "@goodfiles/kit";
import { Clock, FunnelX, WarningCircle } from "@phosphor-icons/react";
import {
  type ReactNode,
  type RefObject,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { useText } from "../../core/environment";
import { focusPage } from "../../core/focus";
import type { Place } from "../../core/navigation";
import { showError } from "../../core/notice";
import { useSetting } from "../../core/settings";
import { renewAnswers } from "../home/answers";
import { useToday } from "../home/dates";
import { PATIENCE_MS, useAfter, useWidth } from "../home/hooks";
import { lazyPart, useLoadLater } from "../home/lazy-part";
import { PageFrame } from "../home/page-frame";
import { openSettings } from "../settings/store";
import { FilterButton, filterPanel } from "./filter";
import { isFiltering } from "./groups";
import { List, Outline, pressBeside, recentMenu } from "./list";
import css from "./page.module.css";
import { askToClear, hasRecords, noFilter, useRecent } from "./state";
import { changeFilter, divideAgain, enterRecent, leaveRecent, retry } from "./store";

const conditions = lazyPart(async () => (await import("./filter-panel")).ActiveConditions);
const clearDialog = lazyPart(async () => (await import("./clear-dialog")).ClearDialog);

/** Until a page of the settings declares it. */
const DEFAULT_DAYS = 30;

export function RecentPage({ place }: { place: Extract<Place, { kind: "recent" }> }) {
  const { t } = useText();
  const { open, keeps, files, folders, total, failed, view, filter, clearing } = useRecent();
  const records = useRecent(hasRecords);
  const days = useSetting<number | undefined>("settings.historyDays") ?? DEFAULT_DAYS;
  const scroller = useRef<HTMLDivElement>(null);
  const content = useRef<HTMLDivElement>(null);
  const width = useWidth(content);
  const waited = useAfter(PATIENCE_MS);

  const top = useRef(0);
  useLayoutEffect(() => {
    top.current = enterRecent(place);
    const view = scroller.current;
    return () => {
      leaveRecent(place, view?.scrollTop ?? 0);
      renewAnswers();
    };
  }, [place]);
  // As soon as the list is there, and only once.
  const drawn = open && width > 0 && files !== null;
  useLayoutEffect(() => {
    if (drawn && scroller.current) scroller.current.scrollTop = top.current;
  }, [drawn]);
  const today = useToday();
  // biome-ignore lint/correctness/useExhaustiveDependencies: with every new day
  useEffect(divideAgain, [today]);

  useLoadLater([filterPanel, conditions, recentMenu, clearDialog]);
  useCoveringLine(scroller);
  // It stays while it fades out.
  const [asked, setAsked] = useState(clearing);
  if (clearing && !asked) setAsked(true);

  /** Stands in place of the list, and has the keyboard where the list would have it. */
  const message = !keeps ? "off" : failed ? "failed" : files !== null && !records ? "empty" : null;
  useLayoutEffect(() => {
    if (message && !document.activeElement?.matches(":focus-visible")) focusPage();
  }, [message]);

  let main: ReactNode = null;
  if (message === "off") {
    main = (
      <EmptyState
        icon={Clock}
        title={t("recent.off")}
        actions={
          <Button
            data-page-focus
            onClick={() => void openSettings("settings.privacy").catch(showError)}
          >
            {t("recent.settingsLink")}
          </Button>
        }
      >
        {t("recent.offHint")}
      </EmptyState>
    );
  } else if (message === "failed") {
    main = (
      <EmptyState
        alert
        icon={WarningCircle}
        title={t("recent.failed")}
        actions={
          <Button variant="primary" data-page-focus onClick={retry}>
            {t("recent.retry")}
          </Button>
        }
      >
        {t("recent.failedHint")}
      </EmptyState>
    );
  } else if (files === null) main = waited && <Outline />;
  else if (message === "empty") {
    main = (
      <EmptyState icon={Clock} title={t("recent.empty")}>
        {t("recent.emptyHint")}
      </EmptyState>
    );
  } else if (view.lines.length === 0 && isFiltering(filter)) {
    main = (
      <EmptyState
        icon={FunnelX}
        title={t("recent.filterEmpty")}
        actions={
          <Button data-page-focus onClick={() => changeFilter(noFilter)}>
            {t("recent.clearFilters")}
          </Button>
        }
      >
        {t("recent.filterEmptyHint")}
      </EmptyState>
    );
  } else if (width > 0) main = <List scroller={scroller} width={width} />;

  const isList = message === null && (files === null || view.lines.length > 0);
  const count = total + folders.length;
  return (
    <PageFrame
      title={t("recent.title")}
      scroller={scroller}
      onMouseDown={pressBeside}
      className={css.scroller}
      summary={
        keeps &&
        files !== null &&
        records && (
          <span className={css.summary}>
            {days > 0 ? t("recent.summary", { count, days }) : t("recent.itemCount", { count })}
          </span>
        )
      }
    >
      <p className={css.description}>{t("recent.privacyNotice")}</p>
      {keeps && (
        <div className={css.bar} data-sticky>
          <FilterButton />
          <Button variant="ghost" disabled={!records} onClick={() => askToClear(true)}>
            {t("recent.command.clear")}
          </Button>
        </div>
      )}
      {keeps && isFiltering(filter) && <conditions.Part />}
      <div
        ref={content}
        className={css.content}
        data-message={!isList || undefined}
        data-bar={keeps || undefined}
        aria-busy={files === null && message === null}
        {...(message === "empty" && { "data-page-focus": true, tabIndex: -1 })}
      >
        {main}
      </div>
      {asked && <clearDialog.Part />}
    </PageFrame>
  );
}

/**
 * Marks the lowest of the elements that stay at the top while something goes on below it.
 * Directly on the elements, because this happens while the page scrolls.
 */
function useCoveringLine(scroller: RefObject<HTMLElement | null>): void {
  useLayoutEffect(() => {
    const view = scroller.current;
    if (!view) return;
    let marked: Element | undefined;
    const look = () => {
      const covering = [...view.querySelectorAll("[data-sticky]")].findLast((each) => {
        const next = each.nextElementSibling?.getBoundingClientRect();
        // Half a pixel, because positions are rounded when the page is enlarged.
        return next && next.top < each.getBoundingClientRect().bottom - 0.5;
      });
      if (covering === marked) return;
      marked?.removeAttribute("data-covers");
      covering?.setAttribute("data-covers", "");
      marked = covering;
    };
    const changed = new ResizeObserver(look);
    for (const each of [view, ...view.children]) changed.observe(each);
    view.addEventListener("scroll", look, { passive: true });
    return () => {
      changed.disconnect();
      view.removeEventListener("scroll", look);
    };
  }, [scroller]);
}
