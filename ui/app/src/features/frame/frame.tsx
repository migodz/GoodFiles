import { CurrentPage, SlotContent } from "../../core/app";
import { useText } from "../../core/environment";
import { placeOf, useActiveTab } from "../../core/navigation";
import { useSetting } from "../../core/settings";
import { FloatingSidebar } from "./floating-sidebar";
import css from "./frame.module.css";
import { useLocations } from "./locations";
import { Sidebar } from "./sidebar";
import { TitleBar } from "./title-bar";
import { useLayoutSteps } from "./use-layout-steps";

export function Frame() {
  const layout = useLayoutSteps();
  const open = useSetting<boolean>("frame.sidebarOpen") && !layout.floating;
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
      {layout.floating && (
        <FloatingSidebar>
          <Sidebar />
        </FloatingSidebar>
      )}
      <div className={css.main}>
        <TitleBar showSidebarButton={!open} />
        <main className={css.page} aria-label={t("frame.content")}>
          <CurrentPage fallback={<NoPage />} />
        </main>
        <SlotContent name="actionBar" />
      </div>
      <SlotContent name="preview" />
    </div>
  );
}

function NoPage() {
  const { t } = useText();
  const { kind } = placeOf(useActiveTab());
  const { loaded } = useLocations();
  if (kind !== "home") return <p className={css.empty}>{t("frame.noPage")}</p>;
  return loaded && <p className={css.empty}>{t("frame.noLocations")}</p>;
}
