import type { Tag } from "@goodfiles/contracts";
import { TagDot, tip } from "@goodfiles/kit";
import { Check, GearSix, MagnifyingGlass, Minus, Plus } from "@phosphor-icons/react";
import {
  type KeyboardEvent,
  type ReactNode,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { call } from "../../core/bridge";
import { useText } from "../../core/environment";
import { navigate } from "../../core/navigation";
import { showError } from "../../core/notice";
import { loadTags, useTags } from "../../core/tags";
import { type Share, shareOf, useAssigned } from "./assigned";
import { LONGEST_TAG, rarestColor, tagKey } from "./names";
import { addTag } from "./store";
import css from "./tag-picker.module.css";

interface Props {
  /** Of the items that get the tags. It has to stay the same array. */
  paths: readonly string[];
  /** Closes the whole menu. */
  onClose: () => void;
  /** Goes back to the menu that this one belongs to. */
  onBack?: () => void;
}

interface Found {
  /** What was typed. */
  text: string;
  tags: readonly Tag[];
}

/** Those that are read or written like this. Everything until something is typed. */
async function search(text: string, tags: readonly Tag[]): Promise<Found> {
  if (tagKey(text) === "") return { text, tags };
  const { matches } = await call("search.matchTexts", {
    text: text.trim(),
    candidates: tags.map(({ name }) => name),
  });
  const own = matches.map(({ candidate }) => tags[candidate]).filter((tag) => tag !== undefined);
  return { text, tags: own };
}

type Row = { id: string; tag: Tag } | { id: "create"; name: string } | { id: "manage" };

const rowsOf = ({ text, tags }: Found, all: readonly Tag[]): Row[] => {
  const key = tagKey(text);
  const isNew = key !== "" && !all.some(({ name }) => tagKey(name) === key);
  return [
    ...tags.map((tag) => ({ id: `tag-${tag.id}`, tag })),
    ...(isNew ? [{ id: "create" as const, name: text.trim() }] : []),
    { id: "manage" },
  ];
};

/** Finds tags and gives them to items, or takes them away. It stays open for several. */
export function TagPicker({ paths, onClose, onBack }: Props) {
  const { t } = useText();
  const tags = useTags((state) => state.tags);
  const { counts, toggle } = useAssigned(paths);
  const [text, setText] = useState("");
  const [found, setFound] = useState<Found>({ text: "", tags });
  const [active, setActive] = useState<string | null>(null);
  /** The search for what the field holds. */
  const latest = useRef<Promise<Found>>(undefined);
  /** Enter was pressed before that search had its result. */
  const entered = useRef(false);
  const base = useId();
  useEffect(() => {
    if (!useTags.getState().loaded) loadTags().catch(showError);
  }, []);

  useEffect(() => {
    let wanted = true;
    // Without the reading of the names, their letters still find them.
    const own = search(text, tags).catch(() => ({
      text,
      tags: tags.filter(({ name }) => tagKey(name).includes(tagKey(text))),
    }));
    latest.current = own;
    void own.then((result) => wanted && setFound(result));
    return () => {
      wanted = false;
    };
  }, [text, tags]);

  // While nothing is typed there is nothing to wait for.
  const shown = tagKey(text) === "" ? { text, tags } : found;
  const rows = rowsOf(shown, tags);
  const typing = tagKey(shown.text) !== "";
  /** The first one is meant after typing, but not when the menu has just opened. */
  const currentOf = (own: readonly Row[], isTyped: boolean) =>
    own.find(({ id }) => id === active) ?? (isTyped ? own[0] : undefined);
  const current = currentOf(rows, typing);
  const idOf = (row: Row) => `${base}-${row.id}`;
  const currentId = current && idOf(current);
  useLayoutEffect(() => {
    if (currentId) document.getElementById(currentId)?.scrollIntoView({ block: "nearest" });
  }, [currentId]);

  const type = (value: string) => {
    setText(value);
    setActive(null);
  };
  const choose = (row: Row | undefined) => {
    if (!row) return;
    if ("tag" in row) return void toggle(row.tag);
    if (row.id === "manage") {
      onClose();
      return navigate.to({ kind: "tags" });
    }
    if (!("name" in row)) return;
    const { name } = row;
    type("");
    addTag(name, rarestColor(tags), true).then((id) => toggle({ id, name }), showError);
  };
  const step = (by: number) => {
    const at = current ? rows.indexOf(current) : -1;
    const from = at < 0 && by < 0 ? 0 : at;
    setActive(rows.at((from + by) % rows.length)?.id ?? null);
  };
  const onKeyDown = (event: KeyboardEvent) => {
    if (event.nativeEvent.isComposing || event.altKey) return;
    const empty = text === "";
    const act = (action: () => void) => {
      event.preventDefault();
      event.stopPropagation();
      action();
    };
    switch (event.key) {
      case "ArrowDown":
        return act(() => step(1));
      case "ArrowUp":
        return act(() => step(-1));
      case "ArrowLeft":
        return empty && onBack ? act(onBack) : undefined;
      case "Escape":
        return act(() => !event.repeat && (onBack ?? onClose)());
      case "Tab":
        return act(onClose);
      case "Enter":
        return act(() => {
          if (event.repeat) return;
          if (shown.text === text) return choose(current);
          // What was typed has not been looked for yet.
          if (entered.current) return;
          entered.current = true;
          void latest.current?.then((result) => {
            entered.current = false;
            const own = rowsOf(result, tags);
            choose(currentOf(own, tagKey(result.text) !== ""));
          });
        });
      default: {
        if (!empty || event.ctrlKey || !/^[1-9]$/.test(event.key)) return;
        const tag = tags[Number(event.key) - 1];
        if (tag) act(() => !event.repeat && void toggle(tag));
      }
    }
  };
  const optionOf = (row: Row) => ({
    id: idOf(row),
    active: row.id === current?.id,
    onEnter: () => active !== row.id && setActive(row.id),
    onChoose: () => choose(row),
  });
  const create = rows.find((row) => "name" in row);
  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: the keys are those of the field in it
    <div className={css.picker} onKeyDown={onKeyDown}>
      <div className={css.search}>
        <MagnifyingGlass size={15} aria-hidden />
        <input
          role="combobox"
          aria-expanded
          aria-autocomplete="list"
          aria-controls={`${base}-list`}
          aria-activedescendant={currentId}
          aria-label={t("tags.findOrCreate")}
          placeholder={t("tags.findOrCreate")}
          maxLength={LONGEST_TAG}
          spellCheck={false}
          value={text}
          onChange={(event) => type(event.target.value)}
        />
      </div>
      <div className={css.divider} />
      <div id={`${base}-list`} role="listbox" aria-multiselectable aria-label={t("tags.tags")}>
        <div role="presentation" className={css.tags}>
          {shown.tags.map((tag, i) => {
            const share = shareOf(counts, tag.id, paths.length);
            const digit = !typing && i < 9 ? i + 1 : null;
            return (
              <Option
                key={tag.id}
                {...optionOf({ id: `tag-${tag.id}`, tag })}
                icon={<TagDot color={tag.color} />}
                share={share}
                shortcut={digit === null ? undefined : String(digit)}
                hint={share === "some" ? t("tags.partial") : undefined}
              >
                {tag.name}
              </Option>
            );
          })}
        </div>
        {create && "name" in create && (
          <Option {...optionOf(create)} icon={<Plus size={16} aria-hidden />}>
            {t("tags.createNamed", { name: create.name })}
          </Option>
        )}
        {(shown.tags.length > 0 || create) && <div className={css.divider} />}
        <Option {...optionOf({ id: "manage" })} icon={<GearSix size={16} aria-hidden />}>
          {t("tags.command.manage")}
        </Option>
      </div>
    </div>
  );
}

interface OptionProps {
  id: string;
  active: boolean;
  onEnter: () => void;
  onChoose: () => void;
  icon: ReactNode;
  /** Only for a tag. */
  share?: Share;
  shortcut?: string | undefined;
  hint?: string | undefined;
  children: string;
}

function Option(props: OptionProps) {
  const { id, active, onEnter, onChoose, icon, share, shortcut, hint, children } = props;
  return (
    // biome-ignore lint/a11y/useKeyWithClickEvents: the field has the keyboard
    <div
      id={id}
      role="option"
      aria-selected={active}
      aria-checked={share && (share === "some" ? "mixed" : share === "all")}
      aria-keyshortcuts={shortcut}
      {...(hint && tip(hint))}
      className={css.row}
      onPointerMove={onEnter}
      onMouseDown={(event) => event.preventDefault()}
      onClick={onChoose}
    >
      <span className={css.icon}>{icon}</span>
      <span className={css.name}>{children}</span>
      {share === "all" && <Check className={css.mark} size={16} aria-hidden />}
      {share === "some" && <Minus className={css.mark} size={16} aria-hidden />}
      {share === "none" && shortcut && (
        <span className={css.digit} aria-hidden>
          {shortcut}
        </span>
      )}
    </div>
  );
}
