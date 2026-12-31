import { Button, EmptyState } from "@goodfiles/kit";
import { ArrowClockwise, HardDrives } from "@phosphor-icons/react";
import { useState } from "react";
import { CurrentPage, SlotContent } from "../../core/app";
import { useText } from "../../core/environment";
import { loadLocations, useLocations } from "../../core/locations";
import { placeOf, useActiveTab } from "../../core/navigation";
import { useSetting } from "../../core/settings";
import { FloatingSidebar } from "./floating-sidebar";
import css from "./frame.module.css";
import { Sidebar } from "./sidebar";
import sidebar from "./sidebar.module.css";
import { TitleBar } from "./title-bar";
import { useLayoutSteps } from "./use-layout-steps";

export function Frame() {
  const layout = useLayoutSteps();
  const open = useSetting<boolean>("frame.sidebarOpen") && !layout.floating;
  const moves = useMoves(open);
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
      {layout.floating ? (
        <FloatingSidebar>
          <Sidebar />
        </FloatingSidebar>
      ) : (
        <div className={sidebar.docked} inert={!open} data-moves={moves}>
          <Sidebar />
        </div>
      )}
      {/* Notices stand in the middle of it. */}
      <div className={css.main} data-content>
        <TitleBar showSidebarButton={!open} />
        <main
          data-area="page"
          data-moves={moves}
          className={css.page}
          aria-label={t("frame.content")}
        >
          <CurrentPage
            fallback={
              <div className={css.noPage}>
                <NoPage />
              </div>
            }
          />
        </main>
        <SlotContent name="actionBar" />
      </div>
      <SlotContent name="preview" />
    </div>
  );
}

/** The last change of the sidebar, `undefined` before the first: the start has no motion. */
function useMoves(open: boolean): "open" | "closed" | undefined {
  const [{ last, moves }, set] = useState<{ last: boolean; moves?: "open" | "closed" }>({
    last: open,
  });
  if (last !== open) set({ last: open, moves: open ? "open" : "closed" });
  return moves;
}

function NoPage() {
  const { t } = useText();
  const { kind } = placeOf(useActiveTab());
  const { loaded, error } = useLocations();
  if (kind !== "home") return <EmptyState title={t("frame.noPage")} />;
  if (!loaded) return null;
  return (
    <EmptyState
      alert={error !== null}
      icon={HardDrives}
      title={t(error ? "frame.locationsFailed" : "frame.noLocations")}
      actions={
        <Button icon={ArrowClockwise} onClick={() => void loadLocations()}>
          {t("frame.retry")}
        </Button>
      }
    >
      {t(error ? `error.${error.code}` : "frame.noLocationsHint")}
    </EmptyState>
  );
}
