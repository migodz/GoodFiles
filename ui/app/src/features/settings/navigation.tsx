import { ignoreHeldKey, ScrollArea, TextField } from "@goodfiles/kit";
import { MagnifyingGlass } from "@phosphor-icons/react";
import { Fragment, type KeyboardEvent, useEffect, useId, useRef, useState } from "react";
import { useEnvironment, useText } from "../../core/environment";
import { showError } from "../../core/notice";
import css from "./navigation.module.css";
import { candidatesOf, type Found, searchSettings } from "./search";
import { openSettings, sections, sectionTitle, showSection, useSettingsWindow } from "./store";

/** `id` of the page beside the navigation. */
export const PANEL = "settings-panel";

export function Navigation() {
  const text = useText();
  const { t } = text;
  const version = useEnvironment((state) => state.info?.version);
  const [query, setQuery] = useState("");
  const [found, setFound] = useState<readonly Found[] | null>(null);
  const [active, setActive] = useState(0);
  const list = useId();
  const scroller = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const wanted = query.trim();
    if (!wanted) return setFound(null);
    let stale = false;
    searchSettings(wanted, candidatesOf(sections(), text)).then((results) => {
      if (stale) return;
      setFound(results);
      setActive(0);
    }, showError);
    return () => {
      stale = true;
    };
  }, [query, text]);

  const choose = (result: Found | undefined) => {
    if (result) openSettings(result.section, result.entry ?? PANEL).catch(showError);
  };
  const onKeyDown = (event: KeyboardEvent) => {
    if (event.nativeEvent.isComposing) return;
    if (event.key === "Escape" && query) {
      event.preventDefault();
      if (!event.repeat) setQuery("");
    }
    const by = { ArrowDown: 1, ArrowUp: -1 }[event.key];
    if (!by || !found?.length) return;
    event.preventDefault();
    setActive((active + by + found.length) % found.length);
  };
  return (
    <div className={css.navigation}>
      <h1 className={css.title}>{t("settings.title")}</h1>
      <div className={css.search}>
        <TextField
          label={t("settings.searchPlaceholder")}
          hideLabel
          size="compact"
          placeholder={t("settings.searchPlaceholder")}
          icon={MagnifyingGlass}
          clearLabel={t("settings.clearSearch")}
          value={query}
          onChange={setQuery}
          onKeyDown={onKeyDown}
          onSubmit={() => choose(found?.[active])}
          role="combobox"
          aria-autocomplete="list"
          aria-expanded={found !== null && found.length > 0}
          aria-controls={found?.length ? list : undefined}
          aria-activedescendant={found?.length ? `${list}-${active}` : undefined}
        />
      </div>
      <p className={css.empty} role="status">
        {found?.length === 0 && t("settings.searchEmpty", { query: query.trim() })}
      </p>
      <ScrollArea scroller={scroller} className={css.scroll}>
        {found ? (
          <Results id={list} found={found} active={active} onChoose={choose} />
        ) : (
          <Sections />
        )}
      </ScrollArea>
      <p className={css.version}>{version && t("settings.versionFooter", { version })}</p>
    </div>
  );
}

function Sections() {
  const { t } = useText();
  const current = useSettingsWindow((state) => state.section);
  const all = sections();
  const tabs = useRef<HTMLDivElement>(null);
  const onKeyDown = (event: KeyboardEvent) => {
    ignoreHeldKey(event);
    if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
    const at = all.findIndex(({ id }) => id === current);
    const next = {
      ArrowDown: at + 1,
      ArrowUp: at - 1,
      Home: 0,
      End: all.length - 1,
    }[event.key];
    if (next === undefined) return;
    event.preventDefault();
    const section = all.at(next % all.length);
    if (!section) return;
    showSection(section.id);
    tabs.current?.querySelector<HTMLElement>(`#${CSS.escape(tabId(section.id))}`)?.focus();
  };
  return (
    <div
      ref={tabs}
      role="tablist"
      aria-orientation="vertical"
      aria-label={t("settings.title")}
      className={css.list}
      onKeyDown={onKeyDown}
    >
      {all.map(({ id, icon: Glyph, order }, i) => {
        const before = all[i - 1]?.order ?? order;
        const divided = Math.floor(before / 100) !== Math.floor(order / 100);
        return (
          <Fragment key={id}>
            {divided && <div className={css.gap} />}
            <button
              type="button"
              id={tabId(id)}
              role="tab"
              className={css.item}
              aria-selected={id === current}
              aria-controls={PANEL}
              tabIndex={id === current ? 0 : -1}
              onClick={() => showSection(id)}
            >
              <Glyph size={18} aria-hidden />
              <span className={css.label}>{t(sectionTitle(id))}</span>
            </button>
          </Fragment>
        );
      })}
    </div>
  );
}

const tabId = (section: string) => `tab-${section}`;

interface ResultsProps {
  id: string;
  found: readonly Found[];
  active: number;
  onChoose: (result: Found) => void;
}

function Results({ id, found, active, onChoose }: ResultsProps) {
  const { t } = useText();
  const list = useRef<HTMLDivElement>(null);
  useEffect(() => {
    list.current?.children[active]?.scrollIntoView({ block: "nearest" });
  }, [active]);
  return (
    <div ref={list} id={id} role="listbox" aria-label={t("settings.results")} className={css.list}>
      {found.map((result, i) => (
        // biome-ignore lint/a11y/useKeyWithClickEvents: the search field has the keys
        <div
          key={`${result.section} ${result.entry}`}
          id={`${id}-${i}`}
          role="option"
          aria-selected={i === active}
          className={css.result}
          // The search field keeps the keyboard until the setting receives it.
          onMouseDown={(event) => event.preventDefault()}
          onClick={() => onChoose(result)}
        >
          <span className={css.label}>{marked(result)}</span>
          <span className={css.where}>{t(sectionTitle(result.section))}</span>
        </div>
      ))}
    </div>
  );
}

function marked({ label, highlights }: Found) {
  let at = 0;
  return (
    <>
      {highlights.map(({ start, end }) => {
        const before = label.slice(at, start);
        at = end;
        return (
          <Fragment key={start}>
            {before}
            <mark>{label.slice(start, end)}</mark>
          </Fragment>
        );
      })}
      {label.slice(at)}
    </>
  );
}
