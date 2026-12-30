import { Button, EmptyState } from "@goodfiles/kit";
import { Clock, FunnelX, WarningCircle } from "@phosphor-icons/react";
import { type ReactNode, useEffect, useLayoutEffect, useRef } from "react";
import { useText } from "../../core/environment";
import type { Place } from "../../core/navigation";
import { showError } from "../../core/notice";
import { useSetting } from "../../core/settings";
import { renewAnswers } from "../home/answers";
import { useToday } from "../home/dates";
import { PATIENCE_MS, useAfter, useWidth } from "../home/hooks";
import { PageFrame } from "../home/page-frame";
import { useKeepsRecent } from "../home/store";
import { openSettings } from "../settings/store";
import { ClearDialog } from "./clear-dialog";
import { ActiveConditions, FilterButton } from "./filter";
import { isFiltering, noFilter } from "./groups";
import { List, pressBeside } from "./list";
import css from "./page.module.css";
import {
  askToClear,
  divideAgain,
  enterRecent,
  hasRecords,
  leaveRecent,
  retry,
  setFilter,
  useRecent,
} from "./store";

/** Until a page of the settings declares it. */
const DEFAULT_DAYS = 30;

export function RecentPage({ place }: { place: Extract<Place, { kind: "recent" }> }) {
  const { t } = useText();
  const { open, files, folders, total, failed, view, filter } = useRecent();
  const records = useRecent(hasRecords);
  const keeps = useKeepsRecent();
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

  let main: ReactNode = null;
  if (!keeps) {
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
  } else if (failed) {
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
  else if (!records) {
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
          <Button data-page-focus onClick={() => setFilter(noFilter)}>
            {t("recent.clearFilters")}
          </Button>
        }
      >
        {t("recent.filterEmptyHint")}
      </EmptyState>
    );
  } else if (width > 0) main = <List scroller={scroller} width={width} />;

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
        <div className={css.bar}>
          <FilterButton />
          <Button variant="ghost" disabled={!records} onClick={() => askToClear(true)}>
            {t("recent.command.clear")}
          </Button>
        </div>
      )}
      {keeps && <ActiveConditions />}
      <div ref={content} className={css.content}>
        {main}
      </div>
      <ClearDialog />
    </PageFrame>
  );
}

/** Rows that are still on their way. */
function Outline() {
  return (
    <div aria-hidden="true" className={css.outline}>
      {[210, 164, 238, 142, 196, 176, 220].map((width, index) => (
        <div key={width} style={{ opacity: 1 - index * 0.12 }}>
          <span className={css.block} style={{ width: 24, height: 24 }} />
          <span className={css.block} style={{ width }} />
        </div>
      ))}
    </div>
  );
}
