import type { ScreenState } from "../../core/feature";

const state = (name: string, message: string): ScreenState => ({
  name: `transfers-${name}`,
  query: { page: "transfers", state: name },
  shows: { message },
});

export default [
  { name: "transfers", query: { page: "transfers" }, shows: { message: "transfers.pauseAll" } },
  state("empty", "transfers.empty"),
  state("preparing", "transfers.preparing"),
  state("paused", "transfers.paused"),
  state("interrupted", "transfers.connectionLost"),
  state("failed", "transfers.elevate"),
  state("ended", "transfers.completed"),
] satisfies ScreenState[];
