import { FileGlyph, FileName, IconButton, VirtualRows } from "@goodfiles/kit";
import tokens from "@goodfiles/tokens/tokens.json";
import { ArrowLeft, ArrowRight } from "@phosphor-icons/react";
import { type KeyboardEvent, useCallback, useEffect, useRef, useSyncExternalStore } from "react";
import { SlotContent } from "../../core/app";
import { runCommand } from "../../core/commands";
import { useText } from "../../core/environment";
import { folderName, navigate, type Place } from "../../core/navigation";
import css from "./folder-page.module.css";
import { formatDate } from "./format-date";
import { moveCurrent, openFolder, useFolder } from "./store";

const compactQuery = matchMedia(`(max-height: ${tokens.layout.compactHeight - 1}px)`);
const watchCompact = (changed: () => void) => {
  compactQuery.addEventListener("change", changed);
  return () => compactQuery.removeEventListener("change", changed);
};

export function FolderPage({ place }: { place: Extract<Place, { kind: "folder" }> }) {
  const { t, number } = useText();
  const { opened, listing, version, error, current } = useFolder();
  const scroller = useRef<HTMLDivElement>(null);
  const compact = useSyncExternalStore(watchCompact, () => compactQuery.matches);
  const rowHeight = Number.parseInt(tokens.size[compact ? "row-compact" : "row"], 10);

  useEffect(() => void openFolder(place.path), [place.path]);

  // biome-ignore lint/correctness/useExhaustiveDependencies: `version` stands for the rows
  const renderRow = useCallback(
    (index: number) => <Row index={index} current={index === current} />,
    [version, current],
  );

  const onKeyDown = (event: KeyboardEvent) => {
    const page = Math.floor((scroller.current?.clientHeight ?? 0) / rowHeight) - 1;
    const target = {
      ArrowDown: current + 1,
      ArrowUp: current - 1,
      PageDown: current + page,
      PageUp: current - page,
      Home: 0,
      End: Number.MAX_SAFE_INTEGER,
    }[event.key];
    if (target === undefined || event.ctrlKey || event.altKey) return;
    event.preventDefault();
    moveCurrent(target);
  };

  const crumbs = opened?.breadcrumbs ?? [];
  const title = crumbs.at(-1)?.label ?? folderName(place.path);
  return (
    <div className={css.page}>
      <div className={css.toolbar}>
        <IconButton
          icon={ArrowLeft}
          label={t("frame.command.back")}
          onClick={() => runCommand("frame.back")}
        />
        <IconButton
          icon={ArrowRight}
          label={t("frame.command.forward")}
          onClick={() => runCommand("frame.forward")}
        />
        <nav className={css.crumbs} aria-label={t("folder.path")}>
          {crumbs.map((crumb, i) => (
            <span key={crumb.path} className={css.crumb}>
              {i > 0 && <span aria-hidden="true">/</span>}
              <button
                type="button"
                aria-current={i === crumbs.length - 1 ? "page" : undefined}
                onClick={() => navigate.to({ kind: "folder", path: crumb.path })}
              >
                {crumb.label}
              </button>
            </span>
          ))}
        </nav>
        <SlotContent name="toolbar" />
      </div>
      <div ref={scroller} className={css.scroller}>
        <h1 className={css.title}>{title}</h1>
        {error && (
          <p role="alert" className={css.notice}>
            {t(`error.${error.code}`)}
          </p>
        )}
        {listing?.complete && listing.rows === 0 && (
          <p className={css.notice}>{t("folder.empty")}</p>
        )}
        {listing && listing.rows > 0 && (
          <div
            role="grid"
            aria-label={title}
            aria-rowcount={listing.rows}
            aria-activedescendant={`folder-row-${current}`}
            tabIndex={0}
            className={css.grid}
            onKeyDown={onKeyDown}
          >
            <div role="row" className={css.columns}>
              <span role="columnheader" className={css.name}>
                {t("folder.items", { count: listing.rows })}
              </span>
              <span role="columnheader" className={css.date}>
                {t("folder.modified")}
              </span>
              <span role="columnheader" className={css.size}>
                {t("folder.size")}
              </span>
            </div>
            <VirtualRows
              count={listing.rows}
              rowHeight={rowHeight}
              scroller={scroller}
              renderRow={renderRow}
              reveal={current}
            />
          </div>
        )}
      </div>
      <div className={css.status} role="status">
        {listing && !listing.complete && t("folder.loading", { loaded: number(listing.rows) })}
      </div>
    </div>
  );
}

function Row({ index, current }: { index: number; current: boolean }) {
  const text = useText();
  const entry = useFolder.getState().listing?.entryAt(index);
  if (!entry) return null;
  return (
    // biome-ignore lint/a11y/useKeyWithClickEvents: the grid handles keys
    <div
      id={`folder-row-${index}`}
      role="row"
      aria-rowindex={index + 1}
      aria-selected={current}
      className={css.row}
      onClick={() => moveCurrent(index)}
      onDoubleClick={() => {
        const base = useFolder.getState().opened?.path.replace(/\\$/, "");
        if (entry.kind === "folder" && base !== undefined) {
          navigate.to({ kind: "folder", path: `${base}\\${entry.name}` });
        }
      }}
    >
      <span role="gridcell" className={css.name}>
        <FileGlyph kind={entry.kind} size={24} />
        <FileName name={entry.name} extension={entry.extension} />
      </span>
      <span role="gridcell" className={css.date}>
        {entry.modifiedMs !== null && formatDate(new Date(entry.modifiedMs), text)}
      </span>
      <span role="gridcell" className={css.size}>
        {entry.size !== null && text.bytes(entry.size)}
      </span>
    </div>
  );
}
