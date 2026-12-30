import { Button, EmptyState } from "@goodfiles/kit";
import { ArrowClockwise, Plus, Tag as TagIcon, WarningCircle } from "@phosphor-icons/react";
import { useCallback, useEffect, useRef, useState } from "react";
import { HostError } from "../../core/bridge";
import { useText } from "../../core/environment";
import { loadTags, useTags } from "../../core/tags";
import { Page } from "../operations/page";
import { askForNewTag } from "./new-tag-dialog";
import { followUses, keepSelected, showPanel, useSelectedTag, useTagPage } from "./store";
import { TagList } from "./tag-list";
import { TagPanel } from "./tag-panel";
import css from "./tags-page.module.css";

export function TagsPage() {
  const { t } = useText();
  const { tags, loaded } = useTags();
  const panel = useTagPage((state) => state.panel);
  const selected = useSelectedTag();
  const field = useRef<HTMLInputElement>(null);
  useEffect(followUses, []);
  const [failed, setFailed] = useState<string | null>(null);
  const load = useCallback(() => {
    setFailed(null);
    loadTags().catch((error: unknown) =>
      setFailed(error instanceof HostError ? error.info.code : "internal"),
    );
  }, []);
  useEffect(() => {
    if (!useTags.getState().loaded) load();
  }, [load]);
  // The first one stays selected when it moves.
  useEffect(() => keepSelected(selected?.id), [selected?.id]);
  const rename = () => {
    showPanel(true);
    // The panel may only just appear, and a menu gives back the keyboard first.
    setTimeout(() => {
      field.current?.focus();
      field.current?.select();
    });
  };
  const nothing = loaded && tags.length === 0;
  const create = (
    <Button variant="primary" icon={Plus} onClick={() => void askForNewTag()}>
      {t("tags.command.new")}
    </Button>
  );
  return (
    <Page
      title={t("tags.title")}
      parents={[{ label: t("tags.tags"), place: { kind: "tags" } }]}
      summary={loaded && !nothing && t("tags.summary", { count: tags.length })}
      description={t("tags.description")}
      actions={nothing ? undefined : create}
      aside={
        panel && selected ? <TagPanel tag={selected} field={field} onRename={rename} /> : undefined
      }
    >
      {tags.length > 0 && <TagList onRename={rename} />}
      {!loaded && failed && (
        <div className={css.nothing}>
          <EmptyState
            alert
            icon={WarningCircle}
            title={t(`error.${failed}`)}
            actions={
              <Button variant="primary" icon={ArrowClockwise} onClick={load}>
                {t("tags.retry")}
              </Button>
            }
          />
        </div>
      )}
      {nothing && (
        <div className={css.nothing}>
          <EmptyState icon={TagIcon} title={t("tags.emptyTitle")} actions={create}>
            {t("tags.emptyHint")}
          </EmptyState>
        </div>
      )}
    </Page>
  );
}
