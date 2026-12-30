import {
  type ReactNode,
  type RefObject,
  useCallback,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { flushSync } from "react-dom";
import { heightOf, type Line, lineAt } from "./layout";

interface Props {
  lines: readonly Line[];
  scroller: RefObject<HTMLDivElement | null>;
  /** The line that has to be in sight. A new object scrolls once. */
  reveal: { line: number } | null;
  children: (line: Line) => ReactNode;
}

/** Drawn above and below what can be seen. */
const MARGIN = 600;

/** Draws only the lines near the visible part. They can have different heights. */
export function Lines({ lines, scroller, reveal, children }: Props) {
  const box = useRef<HTMLDivElement>(null);
  const [{ from, to }, setRange] = useState({ from: 0, to: 0 });

  const update = useCallback(() => {
    const view = scroller.current;
    if (!view || !box.current) return;
    const top = view.getBoundingClientRect().top - box.current.getBoundingClientRect().top;
    const first = lineAt(lines, top - MARGIN);
    const end = lineAt(lines, top + view.clientHeight + MARGIN) + 1;
    setRange((now) => (now.from === first && now.to === end ? now : { from: first, to: end }));
  }, [lines, scroller]);

  useLayoutEffect(() => {
    const view = scroller.current;
    if (!view) return;
    update();
    // Within the event, so that lines appear in the same frame as the new position.
    const scrolled = () => flushSync(update);
    const resized = new ResizeObserver(scrolled);
    resized.observe(view);
    view.addEventListener("scroll", scrolled, { passive: true });
    return () => {
      resized.disconnect();
      view.removeEventListener("scroll", scrolled);
    };
  }, [update, scroller]);

  // biome-ignore lint/correctness/useExhaustiveDependencies: once for each wish
  useLayoutEffect(() => {
    const view = scroller.current;
    const line = reveal && lines[reveal.line];
    if (!line || !view || !box.current) return;
    const covered = Number.parseFloat(getComputedStyle(view).getPropertyValue("--covered-bottom"));
    const top =
      box.current.getBoundingClientRect().top - view.getBoundingClientRect().top + line.top;
    const over = top + line.height - (view.clientHeight - (covered || 0));
    // The first line also shows what stands above it.
    if (reveal.line === 0) view.scrollTop = 0;
    else if (top < 0) view.scrollTop += top;
    else if (over > 0) view.scrollTop += Math.min(over, top);
    update();
  }, [reveal]);

  return (
    <div ref={box} role="presentation" style={{ position: "relative", height: heightOf(lines) }}>
      {lines.slice(from, to).map((line) => (
        <div
          key={line.items[0]?.index}
          role="presentation"
          style={{
            position: "absolute",
            top: line.top,
            left: 0,
            width: "100%",
            height: line.height,
          }}
        >
          {children(line)}
        </div>
      ))}
    </div>
  );
}
