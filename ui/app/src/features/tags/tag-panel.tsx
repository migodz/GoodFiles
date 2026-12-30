import type { Tag, TaggedItem } from "@goodfiles/contracts";
import {
  Button,
  FileGlyph,
  FileName,
  IconButton,
  MenuButton,
  Switch,
  TagLabel,
  TextField,
} from "@goodfiles/kit";
import { CaretDoubleRight, DotsThree, Trash } from "@phosphor-icons/react";
import { type Ref, useEffect, useId, useRef, useState } from "react";
import { call } from "../../core/bridge";
import { useText } from "../../core/environment";
import { navigate } from "../../core/navigation";
import { showError } from "../../core/notice";
import { now } from "../../core/params";
import { useTags } from "../../core/tags";
import { extensionStart } from "../operations/names";
import { Paper, Picture } from "../operations/pictures";
import { ColorPicker } from "./color-picker";
import { askToMerge } from "./merge-dialog";
import { LONGEST_TAG, tagProblem } from "./names";
import { changeTag, deleteTag, showPanel, useOf } from "./store";
import { useTagEntries } from "./tag-entries";
import { picturedOf } from "./tag-list";
import css from "./tag-panel.module.css";

interface Props {
  tag: Tag;
  /** The field for the name. */
  field: Ref<HTMLInputElement>;
  onRename: () => void;
}

/** Beside the list: what the selected tag looks like, and how it can be changed. */
export function TagPanel({ tag, field, onRename }: Props) {
  const { t } = useText();
  const { items, latest } = useOf(tag.id);
  const single = useTags(({ tags }) => tags.length < 2);
  const entries = useTagEntries(tag, onRename);
  const sidebar = useId();
  const [chosen, setChosen] = useState<string | null>(null);
  return (
    <section className={css.panel} aria-label={tag.name}>
      <div className={css.tools}>
        <IconButton
          icon={CaretDoubleRight}
          label={t("tags.closePanel")}
          onClick={() => showPanel(false)}
        />
        <span className={css.space} />
        <IconButton
          icon={Trash}
          label={t("tags.delete")}
          // The second press of a double click would delete the next one.
          onClick={({ detail }) => detail < 2 && void deleteTag(tag).catch(showError)}
        />
        <MenuButton label={t("operations.moreActions")} align="end" entries={entries}>
          {(trigger) => (
            <IconButton icon={DotsThree} label={t("operations.moreActions")} {...trigger} />
          )}
        </MenuButton>
      </div>
      <div className={css.well} data-empty={latest.length === 0 || undefined}>
        <span className={css.stack} aria-hidden>
          {latest.toReversed().map((item) => (
            <span key={item.path}>
              <Paper of={picturedOf(item)} width={196} height={144} glyph={64} sheet />
            </span>
          ))}
        </span>
        <TagLabel color={tag.color}>{tag.name}</TagLabel>
      </div>
      <div className={css.form}>
        <NameField key={tag.id} tag={tag} field={field} />
        <div className={css.line}>
          <span className={css.label}>{t("tags.color")}</span>
          <ColorPicker value={tag.color} onChange={(color) => changeTag(tag.id, { color })} />
        </div>
        <div className={css.line}>
          <label className={css.wide} htmlFor={sidebar}>
            {t("tags.showInSidebar")}
          </label>
          <Switch
            id={sidebar}
            checked={tag.sidebar}
            onChange={(on) => changeTag(tag.id, { sidebar: on })}
          />
        </div>
        {latest.length > 0 && (
          <>
            <hr />
            <h2 className={css.heading}>{t("tags.recentItems")}</h2>
            <ul className={css.latest}>
              {latest.map((item) => (
                <li key={item.path}>
                  <Latest
                    item={item}
                    chosen={chosen === item.path}
                    onChoose={() => setChosen(item.path)}
                  />
                </li>
              ))}
            </ul>
          </>
        )}
      </div>
      <footer className={css.footer}>
        <Button
          variant="primary"
          disabled={items === 0}
          onClick={() => navigate.to({ kind: "tag", tag: tag.id })}
        >
          {t("tags.openItemsCount", { count: items })}
        </Button>
        <Button disabled={items === 0 || single} onClick={() => void askToMerge(tag)}>
          {t("tags.mergeShort")}
        </Button>
      </footer>
    </section>
  );
}

/** Saved with Enter or on leaving it. What cannot be saved goes back to the name before. */
function NameField({ tag, field }: { tag: Tag; field: Ref<HTMLInputElement> }) {
  const { t } = useText();
  const [name, setName] = useState(tag.name);
  const tags = useTags((state) => state.tags);
  const problem = tagProblem(name, tags, tag.id);
  const save = () => {
    const now = useTags.getState().tags.find(({ id }) => id === tag.id);
    if (!now || problem || name.trim() === now.name) setName(now?.name ?? tag.name);
    else changeTag(tag.id, { name: name.trim() });
  };
  // Also what another window has changed.
  useEffect(() => setName(tag.name), [tag.name]);
  // A page can close without the field losing the keyboard first.
  const leave = useRef(save);
  useEffect(() => {
    leave.current = save;
  });
  useEffect(() => () => leave.current(), []);
  return (
    <div className={css.line}>
      <span className={css.label}>{t("tags.name")}</span>
      <div className={css.field}>
        <TextField
          ref={field}
          hideLabel
          label={t("tags.name")}
          maxLength={LONGEST_TAG}
          value={name}
          onChange={setName}
          onSubmit={() => !problem && save()}
          onBlur={save}
          onKeyDown={(event) => {
            if (event.key !== "Escape" || event.nativeEvent.isComposing) return;
            event.preventDefault();
            event.stopPropagation();
            setName(tag.name);
          }}
          {...(problem && {
            error: t(problem === "empty" ? "tags.nameEmpty" : "tags.nameExists", {
              name: name.trim(),
            }),
          })}
        />
      </div>
    </div>
  );
}

/** Whole days between them, by the calendar. */
const daysAgo = (ms: number): number =>
  Math.round(
    (new Date(now()).setHours(0, 0, 0, 0) - new Date(ms).setHours(0, 0, 0, 0)) / 86_400_000,
  );

interface LatestProps {
  item: TaggedItem;
  chosen: boolean;
  onChoose: () => void;
}

function Latest({ item, chosen, onChoose }: LatestProps) {
  const { t, day } = useText();
  const { path, kind, taggedMs } = item;
  const name = path.slice(path.lastIndexOf("\\") + 1);
  const days = daysAgo(taggedMs);
  const open = () => {
    if (kind === "folder") navigate.to({ kind: "folder", path });
    else call("shell.open", { items: [{ kind: "path", path }], app: null }).catch(showError);
  };
  return (
    <button
      type="button"
      className={css.item}
      aria-pressed={chosen}
      onClick={onChoose}
      onDoubleClick={open}
      onKeyDown={(event) => {
        if (event.key !== "Enter" || event.repeat) return;
        event.preventDefault();
        open();
      }}
    >
      {kind === "image" || kind === "video" ? (
        <Picture of={picturedOf(item)} width={20} height={20} glyph={20} />
      ) : (
        <FileGlyph kind={kind} size={20} />
      )}
      <FileName name={name} extension={name.slice(extensionStart(name, kind === "folder"))} />
      <span className={css.date}>
        {days === 0
          ? t("tags.today")
          : days === 1
            ? t("tags.yesterday")
            : day(new Date(taggedMs), new Date(taggedMs).getFullYear() !== now().getFullYear())}
      </span>
    </button>
  );
}
