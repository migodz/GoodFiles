import { Button, Checkbox, TextField } from "@goodfiles/kit";
import { useState } from "react";
import { useText } from "../../core/environment";
import { showError } from "../../core/notice";
import { useTags } from "../../core/tags";
import { type Asking, ask } from "../operations/ask";
import { type Moment, moment } from "../operations/attention";
import { Dialog } from "../operations/dialog";
import { ColorPicker } from "./color-picker";
import css from "./dialogs.module.css";
import { LONGEST_TAG, rarestColor, tagProblem } from "./names";
import { createTag } from "./store";

/** Resolves to whether a tag was created. */
export const askForNewTag = (since = moment()): Promise<boolean | null> =>
  ask((asking) => <NewTagDialog asking={asking} />, since);

export async function createNewTag(since: Moment): Promise<void> {
  await askForNewTag(since);
}

function NewTagDialog({ asking: { open, answer } }: { asking: Asking }) {
  const { t } = useText();
  const tags = useTags((state) => state.tags);
  const [name, setName] = useState("");
  const [color, setColor] = useState(() => rarestColor(tags));
  const [sidebar, setSidebar] = useState(true);
  // It is among them while the dialog fades out.
  const problem = open ? tagProblem(name, tags) : null;
  const create = () => {
    if (problem) return;
    createTag(name, color, sidebar).catch(showError);
    answer(true);
  };
  return (
    <Dialog
      open={open}
      title={t("tags.command.new")}
      width={480}
      onClose={() => answer(false)}
      onSubmit={create}
      footer={
        <>
          <Button size="large" onClick={() => answer(false)}>
            {t("operations.cancel")}
          </Button>
          <Button size="large" variant="primary" type="submit" disabled={problem !== null}>
            {t("tags.create")}
          </Button>
        </>
      }
    >
      <div className={css.form}>
        <TextField
          label={t("tags.name")}
          placeholder={t("tags.namePlaceholder")}
          maxLength={LONGEST_TAG}
          value={name}
          onChange={setName}
          {...(problem === "exists" && { error: t("tags.nameExists", { name: name.trim() }) })}
        />
        <div className={css.colors}>
          <span className={css.label}>{t("tags.color")}</span>
          <ColorPicker value={color} onChange={setColor} />
        </div>
        <Checkbox checked={sidebar} onChange={setSidebar}>
          {t("tags.showInSidebar")}
        </Checkbox>
      </div>
    </Dialog>
  );
}
