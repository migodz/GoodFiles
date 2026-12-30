import { Button, ConfirmDialog, Keys, type Option, Select, TextField } from "@goodfiles/kit";
import { MagnifyingGlass } from "@phosphor-icons/react";
import {
  type KeyboardEvent,
  memo,
  type ReactNode,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { flushSync } from "react-dom";
import { on } from "../../core/bridge";
import { shortcutOf, shortcutsOf, useShortcutChanges } from "../../core/commands";
import { useText } from "../../core/environment";
import type { CommandSpec } from "../../core/feature";
import { showError } from "../../core/notice";
import { useSettings } from "../../core/settings";
import {
  isGlobalUsual,
  restoreGlobalShortcut,
  setGlobalShortcut,
  useGlobalControl,
  useGlobalShortcut,
} from "../settings/global-shortcut";
import { isUsable, problemOf } from "../settings/recording";
import { SettingsGroup, SettingsPage } from "../settings/rows";
import { matchTexts } from "../settings/search";
import { useShortcutControl } from "../settings/shortcut-control";
import { type Item, readSections } from "./items";
import css from "./page.module.css";
import {
  assign,
  chooseScheme,
  currentScheme,
  hasCustom,
  restoreAll,
  type Scheme,
  sharing,
  titlesOf,
} from "./scheme";
import { FIND } from "./store";

/** What is looked for: a part of a name, or a combination that was pressed. */
interface Query {
  text: string;
  keys: string | null;
}
const NOTHING: Query = { text: "", keys: null };

export default function ShortcutsPage() {
  const text = useText();
  const { t } = text;
  const [query, setQuery] = useState(NOTHING);
  const sections = useMemo(() => readSections(text), [text]);
  const found = useFound(
    query,
    useMemo(() => sections.flatMap(({ items }) => items), [sections]),
  );
  return (
    <div className={css.page}>
      <div className={css.tools}>
        <Find query={query} onChange={setQuery} />
        <SchemeChoice />
        <Restore />
      </div>
      <p className={css.empty} role="status">
        {found?.size === 0 && t("settings.shortcuts.empty")}
      </p>
      <SettingsPage row={43} gap={22}>
        {sections.map(({ group, title, items }) => {
          const shown = found ? items.filter(({ id }) => found.has(id)) : items;
          if (shown.length === 0) return null;
          return (
            <SettingsGroup key={group} title={title}>
              {shown.map((item) => (
                <ItemRow key={item.id} item={item} />
              ))}
            </SettingsGroup>
          );
        })}
      </SettingsPage>
    </div>
  );
}

function hasKeys(item: Item, keys: string): boolean {
  if (item.kind === "command") return shortcutsOf(item.command).includes(keys);
  if (item.kind === "keys") return item.keys.shortcuts?.includes(keys) === true;
  return useGlobalShortcut.getState().shortcut === keys;
}

/** Ids of what is found, or `null` for everything. A row stays when its shortcut changes. */
function useFound(query: Query, items: readonly Item[]): ReadonlySet<string> | null {
  const { keys } = query;
  const wanted = query.text.trim();
  const withKeys = useMemo(
    () => keys && new Set(items.flatMap((item) => (hasKeys(item, keys) ? [item.id] : []))),
    [keys, items],
  );
  const [named, setNamed] = useState<ReadonlySet<string> | null>(null);
  useEffect(() => {
    if (!wanted) return setNamed(null);
    let stale = false;
    const names = items.map(({ title }) => title);
    matchTexts(wanted, names).then((matches) => {
      const ids = matches.flatMap(({ candidate }) => items[candidate]?.id ?? []);
      if (!stale) setNamed(new Set(ids));
    }, showError);
    return () => {
      stale = true;
    };
  }, [wanted, items]);
  return withKeys || (wanted ? named : null);
}

/** Whether the pressed combination is one to look for, and not needed to type or to move. */
function isCombination(event: globalThis.KeyboardEvent): boolean {
  if (event.isComposing || !isUsable(event, false)) return false;
  // Types a character on many keyboards.
  if (event.getModifierState("AltGraph")) return false;
  // Windows itself acts on it.
  if (problemOf(shortcutOf(event)) === "system" && !event.metaKey) return false;
  return event.ctrlKey || event.altKey || event.metaKey || /^F\d+$/.test(event.key);
}

function Find({ query, onChange }: { query: Query; onChange: (query: Query) => void }) {
  const { t } = useText();
  const { text, keys } = query;
  const place = useRef<HTMLDivElement>(null);
  useEffect(
    () =>
      // These never reach the page.
      on("shell.globalShortcutPressed", () => {
        const { shortcut } = useGlobalShortcut.getState();
        if (shortcut && place.current?.contains(document.activeElement)) {
          onChange({ text: "", keys: shortcut });
        }
      }),
    [onChange],
  );
  const onKeyDown = (event: KeyboardEvent) => {
    const { key, nativeEvent } = event;
    if (isCombination(nativeEvent)) {
      // No command runs, here or behind the settings.
      event.preventDefault();
      event.stopPropagation();
      if (!event.repeat) onChange({ text: "", keys: shortcutOf(nativeEvent) });
    } else if (key === "Escape" && (text || keys)) {
      event.preventDefault();
      if (!event.repeat) onChange(NOTHING);
    } else if (keys && (key === "Backspace" || key === "Delete")) {
      event.preventDefault();
      onChange(NOTHING);
    } else if (keys && ([...key].length === 1 || key === "Process")) {
      // What is typed takes the place of the keys.
      flushSync(() => onChange(NOTHING));
    }
  };
  return (
    <div ref={place} id={FIND} className={css.find} data-keys={keys ? "" : undefined}>
      <TextField
        label={t("settings.shortcuts.searchPlaceholder")}
        hideLabel
        placeholder={t("settings.shortcuts.searchPlaceholder")}
        icon={MagnifyingGlass}
        clearLabel={t("settings.clearSearch")}
        value={keys ?? text}
        // An input method or the clipboard adds to the keys, which give way to it.
        onChange={(next) => onChange({ text: keys ? next.replace(keys, "") : next, keys: null })}
        onKeyDown={onKeyDown}
      />
      {keys && (
        <span className={css.pressed} aria-hidden>
          <Keys shortcut={keys} />
        </span>
      )}
    </div>
  );
}

function SchemeChoice() {
  const { t } = useText();
  useShortcutChanges();
  const options: Option<Scheme>[] = [
    { value: "default", label: t("settings.shortcuts.schemeDefault") },
  ];
  if (hasCustom()) options.push({ value: "custom", label: t("settings.shortcuts.schemeCustom") });
  return (
    <div id="shortcuts.scheme" className={css.scheme}>
      <Select
        label={t("shortcuts.scheme")}
        options={options}
        value={currentScheme()}
        onChange={(scheme) => void chooseScheme(scheme)}
        width={190}
      />
    </div>
  );
}

function Restore() {
  const { t } = useText();
  useShortcutChanges();
  const globalUsual = useGlobalShortcut(isGlobalUsual);
  const [asking, setAsking] = useState(false);
  const usual = !hasCustom() && globalUsual;
  return (
    <div id="shortcuts.restore" className={css.restore}>
      <Button
        size="large"
        disabled={usual}
        reason={t("settings.unavailable.shortcutsDefault")}
        onClick={() => setAsking(true)}
      >
        {t("settings.shortcuts.restore")}
      </Button>
      <ConfirmDialog
        open={asking}
        width={500}
        title={t("shortcuts.restoreTitle")}
        description={t("shortcuts.restoreDescription")}
        confirm={t("settings.shortcuts.restore")}
        cancel={t("settings.shortcuts.cancel")}
        onClose={() => setAsking(false)}
        onConfirm={() => {
          setAsking(false);
          void restoreAll();
          void restoreGlobalShortcut();
        }}
      />
    </div>
  );
}

/** Drawn again only when its own shortcut changes: there are many of them. */
const ItemRow = memo(function ItemRow({ item }: { item: Item }) {
  const { id, title } = item;
  if (item.kind === "command") return <CommandRow id={id} title={title} command={item.command} />;
  if (item.kind === "global") return <GlobalRow id={id} title={title} />;
  return (
    <Row id={id} title={title}>
      <FixedKeys shortcuts={item.keys.shortcuts} />
    </Row>
  );
});

function FixedKeys({ shortcuts }: { shortcuts: readonly string[] | undefined }) {
  const { t } = useText();
  const [first] = shortcuts ?? [];
  return (
    <span className={css.fixed}>{first ? <Keys shortcut={first} /> : t("shortcuts.justType")}</span>
  );
}

function CommandRow({ id, title, command }: { id: string; title: string; command: CommandSpec }) {
  const text = useText();
  const joined = useSettings(() => shortcutsOf(command).join("\n"));
  const shortcuts = useMemo(() => (joined ? joined.split("\n") : []), [joined]);
  const { control, ...row } = useShortcutControl({
    id,
    label: title,
    shortcuts,
    usual: command.shortcuts ?? [],
    conflictOf: (next) => {
      for (const shortcut of next) {
        const others = sharing(shortcut, command);
        if (others.length > 0) return { shortcut, name: titlesOf(others, text) };
        if (useGlobalShortcut.getState().shortcut === shortcut) {
          return { shortcut, name: text.t("shortcuts.globalSearch") };
        }
      }
      return null;
    },
    change: async (next) => {
      const global = () => useGlobalShortcut.getState().shortcut;
      if (next.some((each) => each === global())) {
        await setGlobalShortcut(null);
        // It still goes before all others. A notice has said why.
        if (global() !== null) return null;
      }
      // Shown at once. If it cannot be stored, a notice says so and the ones before return.
      void assign(command, next);
      return null;
    },
    onGlobal: (record) => {
      const { shortcut } = useGlobalShortcut.getState();
      if (shortcut) record(shortcut);
    },
  });
  return (
    <Row id={id} title={title} {...row}>
      {control}
    </Row>
  );
}

function GlobalRow({ id, title }: { id: string; title: string }) {
  const { control, ...row } = useGlobalControl(id, title);
  return (
    <Row id={id} title={title} {...row}>
      {control}
    </Row>
  );
}

interface RowProps {
  id: string;
  title: string;
  note?: ReactNode;
  tone?: "warning" | "danger" | undefined;
  disabled?: boolean;
  children: ReactNode;
}

function Row({ id, title, note, tone, disabled, children }: RowProps) {
  return (
    <div
      id={id}
      className={css.row}
      data-tone={tone}
      data-high={note ? "" : undefined}
      data-disabled={disabled || undefined}
    >
      <div className={css.text}>
        <span id={`${id}.name`} className={css.name}>
          {title}
        </span>
        {note && (
          <span id={`${id}.note`} className={css.note} aria-live="polite">
            {note}
          </span>
        )}
      </div>
      {children}
    </div>
  );
}
