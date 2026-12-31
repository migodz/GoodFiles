import type { RecycledSortKey } from "@goodfiles/contracts";
import { Banner, Button, EmptyState, IconButton, MenuButton } from "@goodfiles/kit";
import {
  ArrowClockwise,
  ArrowsDownUp,
  CalendarBlank,
  Database,
  File,
  FolderSimple,
  type Icon,
  SortAscending,
  SortDescending,
  TextAa,
  Trash,
  WarningCircle,
} from "@phosphor-icons/react";
import { useEffect, useRef } from "react";
import { commandEntry, commandTitle } from "../../core/command-items";
import { runCommand, useCommandEnabled } from "../../core/commands";
import { useText } from "../../core/environment";
import { ActionBar } from "../operations/action-bar";
import { Page } from "../operations/page";
import { BinList } from "./bin-list";
import { DriveCards } from "./drive-cards";
import { Panel } from "./panel";
import css from "./recycle-page.module.css";
import { usageOf, useBin } from "./state";
import { followBin, nearlyFull, reload, sortBy } from "./store";

export function RecyclePage() {
  const { t, bytes } = useText();
  const { bins, binsError, drive, items, complete, selection, restoring, ...bin } = useBin();
  const error = bin.error ?? binsError;
  const scroller = useRef<HTMLDivElement>(null);
  useEffect(followBin, []);

  // Drives without a bin have nothing to show, unless something is left in it from before.
  const shown = (bins ?? []).filter(({ enabled, items: count }) => enabled || count > 0);
  const usage = usageOf({ bins: shown, drive });
  const full = shown.some((bin) => (drive === null || bin.drive === drive) && nearlyFull(bin));
  const nothing = complete && !restoring && items.length === 0;
  const canEmpty = useCommandEnabled("recycle-bin.empty");
  const canRestoreAll = useCommandEnabled("recycle-bin.restoreAll");
  return (
    <Page
      title={t("recycle-bin.title")}
      summary={bins && t("recycle-bin.summary", { count: usage.items, size: bytes(usage.bytes) })}
      description={t("recycle-bin.description")}
      scroller={scroller}
      headings
      aside={nothing ? undefined : <Panel />}
      footer={
        selection.size > 1 && (
          <ActionBar
            summary={t("recycle-bin.selectedShort", { count: selection.size })}
            actions={[
              "recycle-bin.restore",
              "recycle-bin.restoreTo",
              "recycle-bin.deletePermanently",
            ]}
            more={[
              commandEntry("recycle-bin.properties", t),
              commandEntry("recycle-bin.selectAll", t),
              commandEntry("recycle-bin.clearSelection", t),
            ]}
          />
        )
      }
    >
      <div className={css.bar}>
        <SortButton takesFocus={nothing} />
        <Button disabled={!canRestoreAll} onClick={() => runCommand("recycle-bin.restoreAll")}>
          {commandTitle("recycle-bin.restoreAll", t)}
        </Button>
        <Button destructive disabled={!canEmpty} onClick={() => runCommand("recycle-bin.empty")}>
          {t(drive === null ? "recycle-bin.emptyAll" : "recycle-bin.emptyDrive")}
        </Button>
      </div>
      {shown.length > 1 && <DriveCards bins={shown} drive={drive} />}
      {full && (
        <p className={css.full}>
          <WarningCircle size={14} aria-hidden />
          {t("recycle-bin.nearlyFull")}
        </p>
      )}
      {error && items.length > 0 && (
        <div className={css.failed}>
          <Banner
            alert
            inside
            icon={WarningCircle}
            title={t("recycle-bin.failed")}
            actions={<Button onClick={reload}>{t("recycle-bin.retry")}</Button>}
          >
            {t(`error.${error.code}`)}
          </Banner>
        </div>
      )}
      {!complete && items.length === 0 && <Loading text={t("recycle-bin.loading")} />}
      {complete && restoring && items.length === 0 && <Loading text={t("recycle-bin.restoring")} />}
      {items.length > 0 && <BinList scroller={scroller} />}
      {nothing && !error && (
        <div className={css.nothing}>
          <EmptyState icon={Trash} title={t("recycle-bin.empty")}>
            {t("recycle-bin.emptyHint")}
          </EmptyState>
        </div>
      )}
      {nothing && error && (
        <EmptyState
          alert
          icon={WarningCircle}
          title={t("recycle-bin.failed")}
          actions={
            <Button variant="primary" icon={ArrowClockwise} onClick={reload}>
              {t("recycle-bin.retry")}
            </Button>
          }
        >
          {t(`error.${error.code}`)}
        </EmptyState>
      )}
    </Page>
  );
}

/** Only seen when it takes a while. */
const Loading = ({ text }: { text: string }) => (
  <p role="status" className={css.loading}>
    {text}
  </p>
);

const SORTS: { sort: RecycledSortKey; label: string; icon: Icon }[] = [
  { sort: "name", label: "recycle-bin.name", icon: TextAa },
  { sort: "originalPath", label: "recycle-bin.originalPath", icon: FolderSimple },
  { sort: "deleted", label: "recycle-bin.deleted", icon: CalendarBlank },
  { sort: "kind", label: "recycle-bin.kind", icon: File },
  { sort: "size", label: "recycle-bin.size", icon: Database },
];

/** `takesFocus`: there is no list to have the keyboard. */
function SortButton({ takesFocus }: { takesFocus: boolean }) {
  const { t } = useText();
  const { sort, descending } = useBin();
  return (
    <MenuButton
      label={t("recycle-bin.sort")}
      align="end"
      entries={[
        { heading: t("recycle-bin.sortBy") },
        ...SORTS.map(({ sort: key, label, icon }) => ({
          id: key,
          label: t(label),
          icon,
          checked: key === sort,
          onSelect: () => key !== sort && sortBy(key),
        })),
        "divider",
        ...[false, true].map((down) => ({
          id: down ? "descending" : "ascending",
          label: t(down ? "recycle-bin.descending" : "recycle-bin.ascending"),
          icon: down ? SortDescending : SortAscending,
          checked: down === descending,
          onSelect: () => sortBy(sort, down),
        })),
      ]}
    >
      {(trigger) => (
        <IconButton
          icon={ArrowsDownUp}
          label={t("recycle-bin.sort")}
          data-page-focus={takesFocus || undefined}
          {...trigger}
        />
      )}
    </MenuButton>
  );
}
