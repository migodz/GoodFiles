import type { Tag } from "@goodfiles/contracts";
import { Button, TagDot } from "@goodfiles/kit";
import { Circle, RadioButton } from "@phosphor-icons/react";
import { type KeyboardEvent, useId, useRef, useState } from "react";
import { call } from "../../core/bridge";
import { useText } from "../../core/environment";
import { showError } from "../../core/notice";
import { useTags } from "../../core/tags";
import { type Asking, ask } from "../operations/ask";
import { Dialog } from "../operations/dialog";
import css from "./dialogs.module.css";
import { mergeInto, useOf } from "./store";

export const askToMerge = (tag: Tag): Promise<boolean> =>
  ask((asking) => <MergeDialog asking={asking} tag={tag} />);

/** Letters typed in quick succession belong together. */
const TYPING_MS = 700;

function MergeDialog({ asking: { open, answer }, tag }: { asking: Asking; tag: Tag }) {
  const { t } = useText();
  const tags = useTags((state) => state.tags);
  // Without the merged one also while the dialog fades out.
  const others = tags.filter(({ id }) => id !== tag.id);
  const [chosen, setChosen] = useState(others[0]?.id);
  const into = others.find(({ id }) => id === chosen) ?? others[0];
  const { items } = useOf(tag.id);
  const [count] = useState(items);
  const group = useId();
  const typed = useRef({ text: "", at: 0 });

  const choose = (id: string) => {
    setChosen(id);
    const field = document.getElementById(`${group}-${id}`);
    field?.focus();
    field?.closest("label")?.scrollIntoView({ block: "nearest" });
  };
  const onKeyDown = async (event: KeyboardEvent) => {
    if (event.key.length !== 1 || event.key === " " || event.ctrlKey || event.altKey) return;
    event.preventDefault();
    const { text, at } = typed.current;
    const again = event.timeStamp - at < TYPING_MS ? text : "";
    typed.current = { text: again + event.key, at: event.timeStamp };
    // Also finds Chinese names by the first letters of their reading.
    const { matches } = await call("search.matchTexts", {
      text: typed.current.text,
      candidates: others.map(({ name }) => name),
    });
    const found = others[matches[0]?.candidate ?? -1];
    if (found) choose(found.id);
  };
  const merge = () => {
    if (!into) return;
    mergeInto(tag, into).catch(showError);
    answer(true);
  };
  return (
    <Dialog
      open={open}
      title={t("tags.mergeTitle", { name: tag.name })}
      description={t("tags.mergeDescription", { count })}
      width={480}
      onClose={() => answer(false)}
      onSubmit={merge}
      actions={
        <>
          <Button size="large" onClick={() => answer(false)}>
            {t("operations.cancel")}
          </Button>
          <Button size="large" variant="primary" type="submit" disabled={!into}>
            {t("tags.mergeConfirm")}
          </Button>
        </>
      }
    >
      <div
        role="radiogroup"
        aria-label={t("tags.mergeTitle", { name: tag.name })}
        className={css.targets}
        onKeyDown={(event) => void onKeyDown(event).catch(() => undefined)}
      >
        {others.map((other) => (
          <Target
            key={other.id}
            tag={other}
            id={`${group}-${other.id}`}
            group={group}
            chosen={other === into}
            onChoose={() => setChosen(other.id)}
          />
        ))}
      </div>
    </Dialog>
  );
}

interface TargetProps {
  tag: Tag;
  id: string;
  group: string;
  chosen: boolean;
  onChoose: () => void;
}

function Target({ tag, id, group, chosen, onChoose }: TargetProps) {
  const { t } = useText();
  const { items } = useOf(tag.id);
  const Mark = chosen ? RadioButton : Circle;
  return (
    <label className={css.target}>
      <input
        id={id}
        type="radio"
        name={group}
        checked={chosen}
        data-initial-focus={chosen || undefined}
        onChange={onChoose}
      />
      <Mark className={css.mark} size={20} weight={chosen ? "fill" : "regular"} aria-hidden />
      <TagDot color={tag.color} />
      <span className={css.name}>{tag.name}</span>
      <span className={css.count}>{t("tags.usage", { count: items })}</span>
    </label>
  );
}
