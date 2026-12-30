// Not for screenshots: ui/app/e2e/later.spec.ts decides here when a part is there.
import { Button } from "@goodfiles/kit";
import { useState } from "react";
import { later } from "../later";
import { useNotice } from "../notice";

/** Read when the test sends the event `part`, and broken when its detail is `false`. */
const Part = later<{ name: string }>(async () => {
  const event = await new Promise((resolve) => addEventListener("part", resolve, { once: true }));
  if (!(event as CustomEvent<boolean>).detail) throw new Error("gone");
  return ({ name }) => <p role="note">{name}</p>;
});

export default function LaterSheet() {
  const [shown, setShown] = useState(false);
  const [pressed, setPressed] = useState(0);
  const problem = useNotice((state) => state.open);
  return (
    <>
      <Button onClick={() => setShown(!shown)}>Show</Button>
      <Button onClick={() => setPressed(pressed + 1)}>Press</Button>
      <output>{pressed}</output>
      {shown && <Part name="Part" />}
      {problem && <p role="alert">Problem</p>}
    </>
  );
}
