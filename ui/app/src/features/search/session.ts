// Asks the host for results. One session belongs to one place that shows them.
import type { SearchFilters, SearchParams, SearchResults } from "@goodfiles/contracts";
import { call, on } from "../../core/bridge";

export type Query = Omit<SearchParams, "id">;

export const noFilters: SearchFilters = {
  within: null,
  outside: [],
  without: [],
  kinds: [],
  extensions: [],
  tags: [],
  withoutTags: [],
  modifiedAfterMs: null,
  modifiedBeforeMs: null,
  minBytes: null,
  maxBytes: null,
  showHidden: false,
  showProtected: false,
};

/** Larger than every number before the page was loaded, as the host expects. */
let lastNumber = Math.floor(Date.now() / 1000);

interface Running {
  number: number;
  receive: (results: SearchResults) => void;
  answered: boolean;
  /** Came before the answer, which is out of date then. */
  early: SearchResults | null;
}

export class SearchSession {
  readonly #session: number;
  #running: Running | null = null;

  /** `session` is unique in the window and below 1,000. */
  constructor(session: number) {
    this.#session = session;
    on("search.resultsChanged", (results) => {
      const running = this.#running;
      if (results.id.session !== session || results.id.number !== running?.number) return;
      if (running.answered) running.receive(results);
      else running.early = results;
    });
  }

  /**
   * Replaces the query before. Gives the first results; `receive` gets those that replace them
   * later. Rejects with `cancelled` when another query has taken its place.
   */
  async run(query: Query, receive: (results: SearchResults) => void): Promise<SearchResults> {
    const running: Running = { number: ++lastNumber, receive, answered: false, early: null };
    this.#running = running;
    const id = { session: this.#session, number: running.number };
    const answer = await call("search.query", { ...query, id });
    running.answered = true;
    return running.early ?? answer;
  }

  /** What is still being looked for is not needed any more. */
  cancel(): void {
    if (!this.#running) return;
    const { number } = this.#running;
    this.#running = null;
    call("search.cancel", { session: this.#session, number }).catch(() => undefined);
  }
}
