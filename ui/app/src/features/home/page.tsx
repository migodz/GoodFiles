import type { Location, RecentItem } from "@goodfiles/contracts";
import {
  Button,
  CapacityBar,
  FileName,
  Menu,
  MenuButton,
  type MenuEntry,
  tip,
} from "@goodfiles/kit";
import { CaretRight, EyeSlash, X } from "@phosphor-icons/react";
import {
  type FocusEvent,
  type KeyboardEvent,
  type MouseEvent,
  type ReactNode,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { tidyEntries } from "../../core/command-items";
import { useText } from "../../core/environment";
import { usesKeyboard } from "../../core/focus";
import { loadLocations, useLocations } from "../../core/locations";
import { folderName, navigate, type Place } from "../../core/navigation";
import { showError } from "../../core/notice";
import { locationIcon } from "../frame/place";
import { details, renewAnswers } from "./answers";
import { inlineDate, useToday } from "./dates";
import { FileStage } from "./file-stage";
import { FolderTile } from "./folder-tile";
import { PATIENCE_MS, useAfter, useWidth } from "./hooks";
import { isMissing, itemEntries } from "./item-menu";
import { useAnswer } from "./lookup";
import { forget, type Item, openInNewTab, openItems } from "./open";
import css from "./page.module.css";
import { PageFrame } from "./page-frame";
import { foldersAbove, nameParts, pathKey } from "./paths";
import { columnsIn, neighbour, place as placeIn, type Row, rowsOf, successor } from "./rows";
import {
  enterHome,
  MOST_FOLDERS,
  MOST_RECENT,
  retryFolders,
  retryRecent,
  setFolderShown,
  shownFolders,
  useHome,
  useKeepsRecent,
} from "./store";

/** Where the keyboard is, and whether that item is also selected. */
interface Position {
  key: string | null;
  selected: boolean;
}

interface OpenMenu {
  key: string;
  item: Item;
  anchor: { x: number; y: number };
}

/** Where the reader was, by history entry. */
const visits = new WeakMap<Place, { top: number; position: Position }>();

const VIEW_ALL = "all";
const MANAGE = "manage";
const isCard = (key: string | null) => key !== null && key !== VIEW_ALL && key !== MANAGE;

const ARROWS = /^(Arrow(Up|Down|Left|Right)|Home|End)$/;

export function HomePage({ place }: { place: Extract<Place, { kind: "home" }> }) {
  const { t } = useText();
  const home = useHome();
  const keeps = useKeepsRecent();
  const { items: locations, loaded: locationsLoaded, error: locationsError } = useLocations();
  const scroller = useRef<HTMLDivElement>(null);
  const content = useRef<HTMLDivElement>(null);
  const width = useWidth(content);
  const waited = useAfter(PATIENCE_MS);
  const [position, setPosition] = useState<Position>(
    () => visits.get(place)?.position ?? { key: null, selected: false },
  );
  const [keyboard, setKeyboard] = useState(usesKeyboard);
  const [menu, setMenu] = useState<OpenMenu | null>(null);
  useToday();

  useLayoutEffect(() => {
    const leave = enterHome();
    return () => {
      leave();
      renewAnswers();
    };
  }, []);

  const across = {
    recent: columnsIn(width, 200, 20, MOST_RECENT),
    folders: columnsIn(width, 140, 18, MOST_FOLDERS),
    locations: columnsIn(width, 280, 18, 3),
  };
  const { recent, recentFailed, folders, foldersFailed, hidden } = home;
  const files = useMemo(
    () => (keeps ? (recent ?? []).slice(0, across.recent) : []),
    [keeps, recent, across.recent],
  );
  // They wrap into a second row in a narrow window.
  const shown = useMemo(() => shownFolders({ folders, hidden }, MOST_FOLDERS), [folders, hidden]);
  const known = (folders !== null || foldersFailed) && width > 0;
  const hasFolders = foldersFailed || shown.length > 0 || hidden.length > 0;

  const rows = useMemo(() => {
    const link = (part: string, key: string): Row => ({ part, cells: [{ key, at: 1 }] });
    const keys = (part: string, paths: readonly string[]) =>
      paths.map((path) => `${part}:${pathKey(path)}`);
    return [
      ...(files.length > 0 ? [link("recent-link", VIEW_ALL)] : []),
      ...rowsOf(
        "file",
        keys(
          "file",
          files.map(({ path }) => path),
        ),
        across.recent,
      ),
      ...(hasFolders && !foldersFailed ? [link("folder-link", MANAGE)] : []),
      ...rowsOf("folder", keys("folder", shown), across.folders),
      ...rowsOf(
        "location",
        keys(
          "location",
          locations.map(({ path }) => path),
        ),
        across.locations,
      ),
    ];
  }, [
    files,
    shown,
    locations,
    hasFolders,
    foldersFailed,
    across.recent,
    across.folders,
    across.locations,
  ]);

  const before = useRef(rows);
  const first = rows.flatMap(({ cells }) => cells).find(({ key }) => isCard(key))?.key ?? null;
  const current =
    position.key === null
      ? first
      : placeIn(rows, position.key)
        ? position.key
        : (successor(before.current, rows, position.key) ?? first);
  const selected = position.selected && isCard(current) ? current : null;
  useLayoutEffect(() => {
    before.current = rows;
    if (position.key !== null && current !== position.key) {
      setPosition(({ selected }) => ({ key: current, selected }));
    }
  }, [rows, position.key, current]);

  const elementOf = (key: string | null) =>
    key === null
      ? null
      : (content.current?.querySelector<HTMLElement>(`[data-key="${CSS.escape(key)}"]`) ?? null);

  // The keyboard goes where the current item is, unless someone is busy elsewhere.
  const begun = useRef(false);
  // After every drawing, because the item can come later than the wish to be there.
  useLayoutEffect(() => {
    const element = elementOf(current);
    if (!element) return;
    const active = document.activeElement;
    const free = begun.current
      ? active === document.body || active?.matches("[data-key]")
      : !active?.matches(":focus-visible");
    begun.current = true;
    if (free && active !== element) element.focus({ preventScroll: true });
  });

  const drawn = width > 0;
  useLayoutEffect(() => {
    if (drawn && scroller.current) scroller.current.scrollTop = visits.get(place)?.top ?? 0;
  }, [place, drawn]);
  const latest = useRef(position);
  latest.current = { key: current, selected: selected !== null };
  useLayoutEffect(() => {
    const view = scroller.current;
    return () => void visits.set(place, { top: view?.scrollTop ?? 0, position: latest.current });
  }, [place]);

  const itemOf = (key: string | null): Item | null => {
    const path = elementOf(key)?.dataset.path;
    return key && path ? { path, folder: !key.startsWith("file:") } : null;
  };
  const openMenu = (key: string | null, anchor?: { x: number; y: number }) => {
    const item = itemOf(key);
    const box = elementOf(key)?.getBoundingClientRect();
    if (!key || !item || !box) return;
    setMenu({ key, item, anchor: anchor ?? { x: box.left + 24, y: box.top + 24 } });
  };
  const open = (key: string | null) => {
    const item = itemOf(key);
    // What is gone cannot be opened, but it can be looked for.
    if (item && isMissing(item)) openMenu(key);
    else if (item) openItems([item]).catch(showError);
  };

  const onKeyDown = (event: KeyboardEvent) => {
    if (event.altKey || event.ctrlKey || event.metaKey || current === null) return;
    const card = isCard(current);
    if (event.key === "Enter" && card) {
      event.preventDefault();
      if (!event.repeat && (keyboard || selected)) open(current);
    } else if (event.key === "Escape" && selected) {
      event.preventDefault();
      setPosition({ key: current, selected: false });
    } else if (event.key === " " && card) {
      event.preventDefault();
      setPosition({ key: current, selected: true });
    } else if (ARROWS.test(event.key)) {
      event.preventDefault();
      // The first arrow key selects the item that the keyboard is at.
      const stay = card && !selected && !keyboard;
      const next = (!stay && neighbour(rows, current, event.key)) || current;
      setPosition({ key: next, selected: isCard(next) });
      const row = placeIn(rows, next)?.row ?? 0;
      // The first row also shows the title above it.
      if (rows[row]?.part === rows[0]?.part || rows[row]?.part === "file") {
        scroller.current?.scrollTo({ top: 0 });
      } else elementOf(next)?.scrollIntoView({ block: "nearest" });
    }
  };
  const keyAt = (event: { target: EventTarget }) =>
    (event.target as Element).closest<HTMLElement>("[data-key]")?.dataset.key ?? null;
  const onFocus = (event: FocusEvent) => {
    setKeyboard(usesKeyboard());
    const key = keyAt(event);
    if (key) setPosition((now) => (now.key === key ? now : { key, selected: false }));
  };
  const onMouseDown = (event: MouseEvent) => {
    setKeyboard(false);
    const key = keyAt(event);
    if (isCard(key)) {
      // The wheel button would start to scroll by itself.
      if (event.button === 1) event.preventDefault();
      else setPosition({ key, selected: true });
    } else if (!(event.target as Element).closest("button")) {
      // Keys go on working after a press on an empty place.
      event.preventDefault();
      elementOf(current)?.focus({ preventScroll: true });
      setPosition({ key: current, selected: false });
    }
  };

  const card = (key: string, path: string) => ({
    "data-key": key,
    "data-path": path,
    "data-page-focus": key === current || undefined,
    role: "option",
    "aria-selected": key === selected,
    tabIndex: key === current ? 0 : -1,
    onDoubleClick: (event: MouseEvent) => {
      if (event.ctrlKey && !key.startsWith("file:")) openInNewTab(path);
      else open(key);
    },
    onAuxClick: (event: MouseEvent) => {
      if (event.button === 1 && !key.startsWith("file:")) openInNewTab(path);
    },
    onContextMenu: (event: MouseEvent) => {
      event.preventDefault();
      openMenu(key, usesKeyboard() ? undefined : { x: event.clientX, y: event.clientY });
    },
  });
  const stop = (key: string) => ({
    "data-key": key,
    "data-page-focus": key === current || undefined,
    tabIndex: key === current ? 0 : -1,
  });

  return (
    <PageFrame title={t("home.title")} scroller={scroller} onMouseDown={onMouseDown}>
      {/* biome-ignore lint/a11y/noStaticElementInteractions: its cards have the keyboard */}
      <div
        ref={content}
        className={css.content}
        data-keyboard={keyboard || undefined}
        style={{
          "--recent": across.recent,
          "--folders": across.folders,
          "--locations": across.locations,
        }}
        onKeyDown={onKeyDown}
        onFocus={onFocus}
      >
        {drawn && (
          <Section
            title={t("home.recent")}
            action={
              files.length > 0 && (
                <button
                  type="button"
                  className={css.link}
                  {...stop(VIEW_ALL)}
                  onClick={() => navigate.to({ kind: "recent" })}
                >
                  {t("home.viewAll")}
                  <CaretRight size={12} aria-hidden />
                </button>
              )
            }
          >
            {(id) => {
              if (!keeps) return <Note title={t("home.recentOff")}>{t("home.recentOffHint")}</Note>;
              if (recentFailed)
                return <Note title={t("home.recentFailed")} onRetry={retryRecent} />;
              if (recent?.length === 0)
                return <Note title={t("home.recentEmpty")}>{t("home.recentEmptyHint")}</Note>;
              if (!recent) {
                return <Outlines count={across.recent} className={css.files} each={css.file} />;
              }
              return (
                <div role="listbox" aria-labelledby={id} className={css.files}>
                  {files.map((file) => (
                    <FileCard
                      key={file.path}
                      file={file}
                      width={(width + 20) / across.recent - 20}
                      card={card(`file:${pathKey(file.path)}`, file.path)}
                    />
                  ))}
                </div>
              );
            }}
          </Section>
        )}
        {/* What comes below waits a moment for the folders, so that it does not have to move. */}
        {drawn && (known || waited) && (
          <>
            {(!known || hasFolders) && (
              <Section
                title={t("home.folders")}
                action={known && !foldersFailed && <Manage stop={stop(MANAGE)} shown={shown} />}
              >
                {(id) => {
                  if (foldersFailed) {
                    return <Note title={t("home.foldersFailed")} low onRetry={retryFolders} />;
                  }
                  if (!known) {
                    const count = across.folders;
                    return <Outlines count={count} className={css.folders} each={css.folder} />;
                  }
                  return (
                    <div role="listbox" aria-labelledby={id} className={css.folders}>
                      {shown.map((path) => (
                        <div
                          key={path}
                          className={css.folder}
                          {...card(`folder:${pathKey(path)}`, path)}
                        >
                          <FolderTile path={path} width={(width + 18) / across.folders - 18} />
                        </div>
                      ))}
                    </div>
                  );
                }}
              </Section>
            )}
            {locationsError ? (
              <Section title={t("home.locations")}>
                {() => (
                  <Note
                    title={t("home.locationsFailed")}
                    low
                    onRetry={() => void loadLocations()}
                  />
                )}
              </Section>
            ) : (
              locationsLoaded &&
              locations.length > 0 && (
                <Section title={t("home.locations")}>
                  {(id) => (
                    <div role="listbox" aria-labelledby={id} className={css.locations}>
                      {locations.map((location) => (
                        <LocationCard
                          key={location.path}
                          location={location}
                          card={card(`location:${pathKey(location.path)}`, location.path)}
                        />
                      ))}
                    </div>
                  )}
                </Section>
              )
            )}
          </>
        )}
      </div>
      {menu && (
        <Menu
          label={folderName(menu.item.path)}
          anchor={menu.anchor}
          entries={menuEntries(menu, t)}
          onClose={() => setMenu(null)}
        />
      )}
    </PageFrame>
  );
}

function menuEntries({ key, item }: OpenMenu, t: (key: string) => string): MenuEntry[] {
  return tidyEntries([
    ...itemEntries([item], t),
    "divider",
    key.startsWith("folder:") && {
      id: "hide",
      label: t("home.hideFromHome"),
      icon: EyeSlash,
      onSelect: () => void setFolderShown(item.path, false),
    },
    !item.folder && {
      id: "remove",
      label: t("home.removeFromRecent"),
      icon: X,
      onSelect: () => void forget([item.path]).catch(showError),
    },
  ]);
}

/** Stand where the cards will be. They can only be seen when those take long. */
function Outlines(props: {
  count: number;
  className: string | undefined;
  each: string | undefined;
}) {
  return (
    <div className={props.className} aria-hidden="true">
      {Array.from({ length: props.count }, (_, index) => (
        // biome-ignore lint/suspicious/noArrayIndexKey: they are all the same
        <div key={index} className={`${props.each} ${css.outline}`} />
      ))}
    </div>
  );
}

function Section(props: {
  title: string;
  action?: ReactNode;
  children: (id: string) => ReactNode;
}) {
  const id = useId();
  return (
    <section className={css.section} aria-labelledby={id}>
      <div className={css.heading}>
        <h2 id={id}>{props.title}</h2>
        {props.action}
      </div>
      {props.children(id)}
    </section>
  );
}

/** Stands in place of the cards and is as high as they are. */
function Note(props: { title: string; low?: boolean; children?: ReactNode; onRetry?: () => void }) {
  const { t } = useText();
  return (
    <div className={css.note} data-low={props.low || undefined} role={props.onRetry && "alert"}>
      <p>{props.title}</p>
      {props.children && <p>{props.children}</p>}
      {props.onRetry && <Button onClick={props.onRetry}>{t("home.retry")}</Button>}
    </div>
  );
}

function Manage({ stop, shown }: { stop: object; shown: readonly string[] }) {
  const { t } = useText();
  const { folders, hidden } = useHome();
  const isIn = (path: string, list: readonly string[]) =>
    list.some((each) => pathKey(each) === pathKey(path));
  const candidates = folders ?? [];
  // Each stays at its place in the menu when it is hidden or shown again.
  const listed = [
    ...candidates.filter((path) => isIn(path, shown) || isIn(path, hidden)),
    ...hidden.filter((path) => !isIn(path, candidates)),
  ];
  const title = t("home.manageFrequent");
  return (
    <MenuButton
      label={title}
      entries={[
        { heading: title },
        ...listed.map((path) => ({
          id: path,
          label: folderName(path),
          several: "box" as const,
          checked: !isIn(path, hidden),
          onSelect: () => void setFolderShown(path, isIn(path, useHome.getState().hidden)),
        })),
      ]}
    >
      {(trigger) => (
        // Arrow keys go on to the next row, as everywhere on the page.
        <button type="button" className={css.link} {...stop} {...trigger} onKeyDown={undefined}>
          {t("home.manage")}
        </button>
      )}
    </MenuButton>
  );
}

function FileCard(props: { file: RecentItem; width: number; card: object }) {
  const { file, width, card } = props;
  const text = useText();
  const { t } = text;
  const missing = useAnswer(details, file.path)?.state === "missing";
  const folder = foldersAbove(file.path).at(-1) ?? "";
  const date = inlineDate(new Date(file.openedMs), text);
  return (
    <div className={css.file} data-missing={missing || undefined} {...card}>
      <FileStage path={file.path} kind={file.kind} width={width} missing={missing} />
      <div className={css.text}>
        <FileName {...nameParts(file.path, false)} />
        <span className={css.context} {...tip(file.path)}>
          {missing ? t("home.missing") : t("home.fileContext", { folder, date })}
        </span>
      </div>
    </div>
  );
}

function LocationCard({ location, card }: { location: Location; card: object }) {
  const { t, bytes } = useText();
  const { path, label, online, checking, totalBytes, freeBytes } = location;
  const Glyph = locationIcon(location);
  const known = online && totalBytes !== null && freeBytes !== null && totalBytes > 0;
  const used = known ? 1 - freeBytes / totalBytes : 0;
  return (
    <div className={css.location} data-away={(!online && !checking) || undefined} {...card}>
      <span className={css.locationHead}>
        <Glyph size={20} aria-hidden />
        <span className={css.locationName} {...tip(path)}>
          {label}
        </span>
        {known && <span className={css.quiet}>{t("home.percent", { value: used })}</span>}
      </span>
      {known && (
        // The words around it say the same.
        <span aria-hidden="true">
          <CapacityBar used={used} label={label} />
        </span>
      )}
      <span className={css.quiet}>
        {known
          ? t("home.driveFree", { free: bytes(freeBytes), total: bytes(totalBytes) })
          : !online && !checking && t("home.notConnected")}
      </span>
    </div>
  );
}
