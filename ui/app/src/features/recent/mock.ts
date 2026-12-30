import type { MockHandlers } from "../../core/mock";
import { startParams } from "../../core/params";
import { askToClear, hasRecords, useRecent } from "./store";

// The records themselves are among the samples of the home page. With the state `clearing`, the
// question before the list is cleared is on screen.
if (startParams.state === "clearing") {
  const stop = useRecent.subscribe((state) => {
    if (!state.open || !hasRecords(state)) return;
    stop();
    askToClear(true);
  });
}

export default {} satisfies MockHandlers;
