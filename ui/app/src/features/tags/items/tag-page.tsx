import { Button, EmptyState, IconButton, MenuButton, Slider, TagDot, tip } from "@goodfiles/kit";
import {
  ArrowClockwise,
  ArrowsDownUp,
  CalendarBlank,
  Database,
  FolderSimple,
  type Icon,
  Image,
  List,
  Minus,
  SortAscending,
  SortDescending,
  SquaresFour,
  Tag as TagIcon,
  TextAa,
  WarningCircle,
} from "@phosphor-icons/react";
import { useEffect, useMemo, useRef } from "react";
import { commandEntry } from "../../../core/command-items";
import { useText } from "../../../core/environment";
import { activeTab, navigate } from "../../../core/navigation";
import { useTag, useTags } from "../../../core/tags";
import { ActionBar } from "../../operations/action-bar";
import { KeyGroup } from "../../operations/key-group";
import { Page } from "../../operations/page";
import { mergedInto } from "../store";
import { useLoadedTags } from "../use-loaded-tags";
import { ItemGrid } from "./item-grid";
import type { Sort } from "./layout";
import { DEFAULT_VIEW, useTagItems } from "./state";
import { changeView, followItems, reload } from "./store";
import css from "./tag-page.module.css";

export function TagPage({ place }: { place: { tag: string } }) {
  const { t } = useText();
  const tag = useTag(place.tag);
  const tagsLoaded = useTags((state) => state.loaded);
  const { tag: shown, loaded, error, items, groups, selection } = useTagItems();
  const scroller = useRef<HTMLDivElement>(null);
  useEffect(() => followItems(place.tag), [place.tag]);
  useEffect(() => {
    if (!tagsLoaded || tag) return;
    const target = mergedInto(place.tag);
    if (target) navigate.replace({ kind: "tag", tag: target });
    // It was deleted, perhaps in another window.
    else if (activeTab().at > 0) navigate.go(-1);
    else navigate.replace({ kind: "tags" });
  }, [tagsLoaded, tag, place.tag]);
  // Not with every step of the keyboard: there can be very many.
  const { away, folders } = useMemo(
    () => ({
      away: items.filter(({ state }) => state === "offline").length,
      folders: new Set(items.map(({ folder }) => folder.toLowerCase())).size,
    }),
    [items],
  );
  const { failed, load } = useLoadedTags();
  if (!tag) {
    return (
      failed && (
        <Page title={t("tags.tags")}>
          <Failed code={failed} onRetry={load} />
        </Page>
      )
    );
  }

  const ready = loaded && shown === tag.id;
  const nothing = ready && items.length === 0;
  const [first] = selection;
  const manage = (
    <Button onClick={() => navigate.to({ kind: "tags" })}>{t("tags.command.manage")}</Button>
  );
  return (
    <Page
      title={tag.name}
      mark={<TagDot color={tag.color} size={14} />}
      parents={[{ label: t("tags.tags"), place: { kind: "tags" } }]}
      summary={ready && !nothing && t("tags.itemsSummary", { count: items.length, folders })}
      description={away > 0 && t("tags.itemsUnavailable", { count: away })}
      scroller={scroller}
      footer={
        selection.size > 0 && (
          <ActionBar
            summary={
              selection.size === 1 && first
                ? first.slice(first.lastIndexOf("\\") + 1)
                : t("tags.selected", { count: selection.size })
            }
            actions={[
              { command: "tags.openItem", shortcut: "Enter" },
              "tags.openLocation",
              { command: "tags.assign", label: "tags.tags" },
              "tags.removeThis",
            ]}
            more={[
              commandEntry("tags.copy", t, { shortcut: "Ctrl+C" }),
              commandEntry("tags.copyPath", t),
            ]}
          />
        )
      }
    >
      {ready && !nothing && <ViewBar>{manage}</ViewBar>}
      {ready && groups.length > 0 && <ItemGrid key={tag.id} scroller={scroller} />}
      {nothing && (
        <div className={css.nothing}>
          <EmptyState icon={TagIcon} title={t("tags.noItems")} actions={manage} />
        </div>
      )}
      {error && !ready && <Failed code={error.info.code} onRetry={reload} />}
    </Page>
  );
}

export function Failed({ code, onRetry }: { code: string; onRetry: () => void }) {
  const { t } = useText();
  return (
    <div className={css.nothing}>
      <EmptyState
        alert
        icon={WarningCircle}
        title={t(`error.${code}`)}
        actions={
          <Button variant="primary" icon={ArrowClockwise} onClick={onRetry}>
            {t("tags.retry")}
          </Button>
        }
      />
    </div>
  );
}

const MODES = [
  { mode: "list", label: "tags.viewList", Glyph: List },
  { mode: "gallery", label: "tags.viewGallery", Glyph: SquaresFour },
] as const;

const SORTS: { sort: Sort; label: string; icon: Icon }[] = [
  { sort: "name", label: "tags.name", icon: TextAa },
  { sort: "modified", label: "tags.modified", icon: CalendarBlank },
  { sort: "size", label: "tags.size", icon: Database },
];

function ViewBar({ children }: { children: React.ReactNode }) {
  const { t } = useText();
  const view = useTagItems((state) => state.view);
  return (
    <div className={css.bar}>
      <KeyGroup className={css.modes}>
        {MODES.map(({ mode, label, Glyph }) => (
          <button
            key={mode}
            type="button"
            aria-pressed={view.mode === mode}
            onClick={() => changeView({ mode })}
          >
            <Glyph size={16} aria-hidden />
            {t(label)}
          </button>
        ))}
      </KeyGroup>
      {view.mode === "gallery" && (
        <span className={css.sizes} {...tip(t("tags.thumbnailSize"))}>
          <Image size={14} aria-hidden />
          <Slider
            label={t("tags.thumbnailSize")}
            min={0}
            max={4}
            value={view.size}
            initial={DEFAULT_VIEW.size}
            valueText={`${view.size + 1} / 5`}
            onChange={(size) => changeView({ size })}
          />
          <Image size={20} aria-hidden />
        </span>
      )}
      <MenuButton
        label={t("tags.sortAndGroup")}
        align="end"
        entries={[
          { heading: t("tags.sortBy") },
          ...SORTS.map(({ sort, label, icon }) => ({
            id: sort,
            label: t(label),
            icon,
            checked: view.sort === sort,
            onSelect: () => changeView({ sort, descending: sort !== "name" }),
          })),
          "divider",
          ...[false, true].map((descending) => ({
            id: descending ? "descending" : "ascending",
            label: t(descending ? "tags.descending" : "tags.ascending"),
            icon: descending ? SortDescending : SortAscending,
            checked: view.descending === descending,
            onSelect: () => changeView({ descending }),
          })),
          "divider",
          { heading: t("tags.groupBy") },
          ...[false, true].map((byFolder) => ({
            id: byFolder ? "folder" : "none",
            label: t(byFolder ? "tags.groupFolder" : "tags.groupNone"),
            icon: byFolder ? FolderSimple : Minus,
            checked: view.byFolder === byFolder,
            onSelect: () => changeView({ byFolder }),
          })),
        ]}
      >
        {(trigger) => (
          <IconButton icon={ArrowsDownUp} label={t("tags.sortAndGroup")} {...trigger} />
        )}
      </MenuButton>
      {children}
    </div>
  );
}
