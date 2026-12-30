import type { SearchResults } from "@goodfiles/contracts";
import { expect, test, vi } from "vitest";
import { connect } from "../../core/bridge";
import { noFilters, type Query, SearchSession } from "./session";

const query: Query = {
  text: "a",
  scope: "names",
  filters: noFilters,
  sort: "relevance",
  descending: false,
  collation: "pinyin",
  offset: 0,
  limit: 10,
};

const results = (id: SearchResults["id"], total: number): SearchResults => ({
  id,
  hits: [],
  total,
  elapsedMs: 1,
  more: false,
  incomplete: false,
  reading: null,
  skipped: 0,
  ignored: [],
  error: null,
  ignored: [],
});

interface Sent {
  id: number;
  method: string;
  params: { id: SearchResults["id"] };
}

function host() {
  const sent: Sent[] = [];
  let receive: (data: unknown) => void = () => undefined;
  connect({
    start: (target) => {
      receive = target.message;
    },
    send: (message) => sent.push(message as Sent),
  });
  return {
    sent,
    answer: ({ id, params }: Sent, total: number) =>
      receive({ id, result: results(params.id, total) }),
    follow: ({ params }: Sent, total: number) =>
      receive({ event: "search.resultsChanged", data: results(params.id, total) }),
  };
}

const at = (sent: Sent[], index: number): Sent => {
  const message = sent[index];
  if (!message) throw new Error("Nothing was sent");
  return message;
};

test("numbers grow with every query", () => {
  const { sent } = host();
  const session = new SearchSession(11);
  void session.run(query, vi.fn());
  void session.run(query, vi.fn());
  expect(at(sent, 1).params.id.number).toBeGreaterThan(at(sent, 0).params.id.number);
  expect(at(sent, 0).params.id.session).toBe(11);
});

test("results that overtake the answer are kept", async () => {
  const { sent, answer, follow } = host();
  const receive = vi.fn();
  const first = new SearchSession(12).run(query, receive);
  follow(at(sent, 0), 7);
  answer(at(sent, 0), 2);
  expect((await first).total).toBe(7);
  expect(receive).not.toHaveBeenCalled();
  follow(at(sent, 0), 9);
  expect(receive).toHaveBeenCalledOnce();
});

test("nothing arrives from a query that was replaced or cancelled", async () => {
  const { sent, answer, follow } = host();
  const receive = vi.fn();
  const session = new SearchSession(13);
  const first = session.run(query, receive);
  answer(at(sent, 0), 1);
  await first;
  void session.run(query, vi.fn());
  follow(at(sent, 0), 5);
  session.cancel();
  follow(at(sent, 1), 5);
  expect(receive).not.toHaveBeenCalled();
  expect(at(sent, 2).method).toBe("search.cancel");
});
