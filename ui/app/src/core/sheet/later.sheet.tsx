// Not for screenshots: ui/app/e2e/later.spec.ts decides here when a part is there.
import { Button } from "@goodfiles/kit";
import { useState } from "react";
import { later, laterRun } from "../later";
import { showError, useNotices } from "../notice";

/** Read when the test sends the event `part`, and broken when its detail is `false`. */
async function read(): Promise<void> {
  const event = await new Promise((resolve) => addEventListener("part", resolve, { once: true }));
  if (!(event as CustomEvent<boolean>).detail) throw new Error("gone");
}

const Part = later<{ name: string }>(async () => {
  await read();
  return ({ name }) => <p role="note">{name}</p>;
});

/** Adds to the text of the page. */
const add = laterRun(async () => {
  await read();
  return (text: string) => {
    document.title += text;
  };
});

export default function LaterSheet() {
  const [shown, setShown] = useState(false);
  const [pressed, setPressed] = useState(0);
  const problem = useNotices((state) => state.notices.length > 0);
  return (
    <>
      <Button onClick={() => setShown(!shown)}>Show</Button>
      <Button onClick={() => setPressed(pressed + 1)}>Press</Button>
      <input
        aria-label="Add"
        onKeyDown={({ key }) => {
          Promise.resolve(add(key)).catch(showError);
        }}
      />
      <output>{pressed}</output>
      {shown && <Part name="Part" />}
      {problem && <p role="alert">Problem</p>}
    </>
  );
}
