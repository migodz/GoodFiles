import { ignoreHeldKey, isCut, ScrollArea, showTip, TextField, tip } from "@goodfiles/kit";
import { MagnifyingGlass } from "@phosphor-icons/react";
import {
  Fragment,
  type KeyboardEvent,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { useEnvironment, useText } from "../../core/environment";
import { showError } from "../../core/notice";
import { useSettings } from "../../core/settings";
import { type Cut, cutAround } from "./cut";
import css from "./navigation.module.css";
import { candidatesOf, type Found, searchSettings } from "./search";
import {
  openSettings,
  PANEL,
  sections,
  sectionTitle,
  setQuery,
  showSection,
  useSettingsWindow,
} from "./store";

export function Navigation() {
  const text = useText();
  const { t } = text;
  const version = useEnvironment((state) => state.info?.version);
  const query = useSettingsWindow((state) => state.query);
  const [found, setFound] = useState<readonly Found[] | null>(null);
  const [active, setActive] = useState(0);
  /** Enter was pressed before the results were there. */
  const chosen = useRef(false);
  const list = useId();
  const scroller = useRef<HTMLDivElement>(null);

  const wanted = query.trim();
  const [answered, setAnswered] = useState("");
  useEffect(() => {
    chosen.current = false;
    if (!wanted) {
      setFound(null);
      setAnswered("");
      return;
    }
    let stale = false;
    searchSettings(wanted, candidatesOf(sections(), text)).then((results) => {
      if (stale) return;
      setFound(results);
      setAnswered(wanted);
      setActive(0);
      const { open } = useSettingsWindow.getState();
      if (chosen.current && results[0] && open) choose(results[0]);
      chosen.current = false;
    }, showError);
    return () => {
      stale = true;
    };
  }, [wanted, text]);

  const submit = () => {
    const result = found?.[active];
    if (answered !== wanted) chosen.current = wanted !== "";
    else if (result) choose(result);
  };
  const onKeyDown = (event: KeyboardEvent) => {
    if (event.nativeEvent.isComposing) return;
    const by = { ArrowDown: 1, ArrowUp: -1 }[event.key];
    if (!by || !found?.length) return;
    event.preventDefault();
    const next = (active + by + found.length) % found.length;
    setActive(next);
    const [name, where] = document.getElementById(`${list}-${next}`)?.children ?? [];
    showTip((name && isCut(name) ? name : where) ?? null);
  };
  return (
    <div className={css.navigation}>
      <h1 className={css.title}>{t("settings.title")}</h1>
      <div className={css.search} data-search>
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
          onSubmit={submit}
          role="combobox"
          aria-autocomplete="list"
          aria-expanded={found !== null && found.length > 0}
          aria-controls={found?.length ? list : undefined}
          aria-activedescendant={found?.length ? `${list}-${active}` : undefined}
        />
      </div>
      <p className={css.empty} role="status">
        {found?.length === 0 && t("settings.searchEmpty", { query: answered })}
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

function choose({ section, entry }: Found): void {
  openSettings(section, entry ?? PANEL).catch(showError);
}

function Sections() {
  const { t } = useText();
  const current = useSettingsWindow((state) => state.section);
  // A page appears with the settings on it.
  useSettings(() =>
    sections()
      .map(({ id }) => id)
      .join(),
  );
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
          aria-label={nameOf(result, t)}
          className={css.result}
          // The search field keeps the keyboard until the setting receives it.
          onMouseDown={(event) => event.preventDefault()}
          onClick={() => onChoose(result)}
        >
          <span className={css.label} {...tip(result.label, { cut: true })}>
            {marked(result.label, result.highlights)}
          </span>
          <Where result={result} />
        </div>
      ))}
    </div>
  );
}

const SEPARATOR = "\n";
const NONE: Found["highlights"] = [];

type Text = ReturnType<typeof useText>;

/** The whole text, also where it is cut on screen. */
function nameOf({ section, entry, label, instead }: Found, t: Text["t"]): string {
  const page = t(entry ? sectionTitle(section) : "settings.title");
  const where = instead ? t("settings.searchMatch", { page, match: instead.text }) : page;
  return t("settings.searchMatch", { page: label, match: where });
}

/** The page, and what matches when it is not the name. */
function Where({ result: { section, entry, instead } }: { result: Found }) {
  const { t } = useText();
  const line = useRef<HTMLSpanElement>(null);
  const page = t(entry ? sectionTitle(section) : "settings.title");
  const [cut, setCut] = useState<Cut>({ page: page.length, from: 0 });
  const { text = "", highlights = NONE } = instead ?? {};
  const between = t("settings.searchMatch", { page: SEPARATOR, match: SEPARATOR })
    .split(SEPARATOR)
    .join("");
  useLayoutEffect(() => {
    if (!line.current || !text) return;
    const next = cutAround(line.current, { page, between, text, matches: highlights });
    setCut((last) => (last.page === next.page && last.from === next.from ? last : next));
  }, [page, between, text, highlights]);
  if (!instead) return <span className={css.where}>{page}</span>;
  const shown = highlights
    .map((range) => ({ start: range.start - cut.from, end: range.end - cut.from }))
    .filter((range) => range.start >= 0);
  const whole = cut.from === 0 && cut.page === page.length;
  return (
    <span
      ref={line}
      className={css.where}
      data-where
      {...tip(t("settings.searchMatch", { page, match: text }), { cut: whole })}
    >
      {cut.page < page.length ? `${page.slice(0, cut.page).trimEnd()}…` : page}
      {between}
      {cut.from > 0 && "…"}
      {marked(text.slice(cut.from), shown)}
    </span>
  );
}

function marked(label: string, highlights: Found["highlights"]) {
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
