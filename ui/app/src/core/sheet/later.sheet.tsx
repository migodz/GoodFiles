// Not for screenshots: ui/app/e2e/later.spec.ts decides here when something is there.
import { Button } from "@goodfiles/kit";
import { Copy } from "@phosphor-icons/react";
import { create } from "zustand";
import { runCommand } from "../commands";
import { installFeatures } from "../feature";
import { later, laterIcons, laterRun } from "../later";
import { useNotices } from "../notice";

const useSheet = create(() => ({ shown: false, page: false, count: 0, ran: "" }));

/** Ends when the test sends the event, with an error when its detail is `false`. */
async function wait(name: string): Promise<void> {
  dispatchEvent(new Event(`${name}:asked`));
  const event = await new Promise((resolve) => addEventListener(name, resolve, { once: true }));
  if (!(event as CustomEvent<boolean>).detail) throw new Error("gone");
}

const Part = later<{ name: string }>(
  async () => {
    await wait("part");
    return ({ name }) => <p role="note">{name}</p>;
  },
  () => useSheet.setState({ shown: false }),
);

/** Like a page, it cannot be closed. */
const Page = later<object>(async () => {
  await wait("page");
  return () => <article>Page</article>;
});

const icon = laterIcons(async () => {
  await wait("icon");
  return { Copy };
});
const CopyLater = icon("Copy");

installFeatures([
  {
    id: "sheet",
    commands: [
      {
        id: "sheet.run",
        run: laterRun(
          async () => {
            await wait("run");
            return (count: number) => useSheet.setState(({ ran }) => ({ ran: `${ran}${count};` }));
          },
          () => useSheet.getState().count,
        ),
      },
    ],
  },
]);

export default function LaterSheet() {
  const { shown, page, count, ran } = useSheet();
  const problem = useNotices(({ notices }) => notices.some(({ kind }) => kind === "error"));
  return (
    <>
      <Button onClick={() => useSheet.setState({ shown: !shown })}>Show</Button>
      <Button onClick={() => useSheet.setState({ count: count + 1 })}>Count</Button>
      <Button onClick={() => runCommand("sheet.run")}>Run</Button>
      <input aria-label="Field" />
      <output aria-label="Count">{count}</output>
      <output aria-label="Ran">{ran}</output>
      {shown && <Part name="Part" />}
      <Button onClick={() => useSheet.setState({ page: true })}>Open</Button>
      {page && <Page />}
      <span data-testid="icon">
        <CopyLater size={18} />
      </span>
      {problem && <p role="alert">Problem</p>}
    </>
  );
}
