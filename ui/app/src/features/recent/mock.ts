import type { MockHandlers } from "../../core/mock";
import { startParams } from "../../core/params";
import { askToClear, hasRecords, noFilter, useRecent } from "./state";

/** Reached only by hand otherwise. The records themselves are samples of the home page. */
const STATES: Readonly<Record<string, () => void>> = {
  clearing: () => askToClear(true),
  filtered: () =>
    void import("./store").then(({ setFilter }) =>
      setFilter({ types: new Set(["documents"]), period: "last7Days" }),
    ),
  "filter-without-results": () =>
    void import("./store").then(({ setFilter }) =>
      setFilter({ ...noFilter, types: new Set(["archives"]) }),
    ),
  "several-selected": () =>
    void import("./store").then(({ select }) => {
      const files = useRecent.getState().view.lines.filter(({ item }) => item && !item.folder);
      select(files[0]?.key ?? "");
      select(files[2]?.key ?? "", "range");
    }),
};

const show = STATES[startParams.state ?? ""];
if (show) {
  const stop = useRecent.subscribe((state) => {
    if (!state.open || !hasRecords(state)) return;
    stop();
    show();
  });
}

export default {} satisfies MockHandlers;
