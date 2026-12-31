import { Toolbar, tip } from "@goodfiles/kit";
import { SlotContent } from "../../core/app";
import { useText } from "../../core/environment";
import { features } from "../../core/feature";
import css from "./folder-page.module.css";
import { folderViews, showAs, useFolderView } from "./views";

/** `folder.list` is named by the message `folder.view.list`. */
const titleOf = (id: string) => id.replace(".", ".view.");

/** Between the title and the items. `empty` only keeps its place, so that nothing moves later. */
export function ViewBar({ empty }: { empty: boolean }) {
  const { t } = useText();
  const chosen = useFolderView();
  const views = folderViews();
  const switches = views.length > 1;
  if (!switches && !features().some((feature) => feature.slots?.toolbar)) return null;
  if (empty) return <div className={css.viewBar} />;
  return (
    <Toolbar label={t("folder.viewBar")} className={css.viewBar}>
      {switches &&
        views.map(({ id, icon: Glyph }) => (
          <button
            key={id}
            type="button"
            className={css.view}
            aria-pressed={id === chosen?.id}
            // Where the name does not fit.
            {...tip(t(titleOf(id)), { cut: true })}
            onClick={() => showAs(id)}
          >
            <Glyph size={16} aria-hidden />
            <span className={css.label}>{t(titleOf(id))}</span>
          </button>
        ))}
      <span className={css.space} />
      <SlotContent name="toolbar" />
    </Toolbar>
  );
}
