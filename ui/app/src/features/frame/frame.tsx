import { CurrentPage, SlotContent } from "../../core/app";
import { useText } from "../../core/environment";
import { useSetting } from "../../core/settings";
import css from "./frame.module.css";
import { Sidebar } from "./sidebar";
import { TitleBar } from "./title-bar";
import { useLayoutSteps } from "./use-layout-steps";

export function Frame() {
  const layout = useLayoutSteps();
  const open = useSetting<boolean>("frame.sidebarOpen") && layout.sidebar > 0;
  const { t } = useText();
  return (
    <div
      className={css.frame}
      style={{
        "--layout-sidebar": `${layout.sidebar}px`,
        "--layout-preview": `${layout.preview}px`,
        "--layout-padding": `${layout.padding}px`,
      }}
    >
      {open && <Sidebar />}
      <div className={css.main}>
        <TitleBar showSidebarButton={!open} />
        <main className={css.page} aria-label={t("frame.content")}>
          <CurrentPage />
        </main>
        <SlotContent name="actionBar" />
      </div>
      <SlotContent name="preview" />
    </div>
  );
}
