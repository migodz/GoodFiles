import { GlyphSprite, Tooltips } from "@goodfiles/kit";
import { type ComponentType, type ReactNode, useEffect, useState } from "react";
import { Questions } from "./confirm";
import { features, pageOf, type Slot } from "./feature";
import { placeOf, useActiveTab } from "./navigation";
import { useNotices } from "./notice";

const slotComponents = (slot: Slot) =>
  features().flatMap((feature) => {
    const Component = feature.slots?.[slot];
    return Component ? [{ id: feature.id, Component }] : [];
  });

/** Everything that features add at one position. */
export function SlotContent({ name }: { name: Slot }) {
  return slotComponents(name).map(({ id, Component }) => <Component key={id} />);
}

/** The page of the active tab, or `fallback` when no feature provides it. */
export function CurrentPage({ fallback }: { fallback: ReactNode }) {
  const tab = useActiveTab();
  const place = placeOf(tab);
  const Page = pageOf(place.kind);
  return Page ? <Page key={tab.id} place={place} /> : fallback;
}

/**
 * There before the first notice, in a quiet moment after the start: screen readers only read out
 * what is added to a place that they know. Not with `later`, which keeps keys from the page while
 * it reads: here nobody has asked for anything.
 */
function NoticePlace() {
  const any = useNotices(({ notices }) => notices.length > 0);
  const [Notices, setNotices] = useState<ComponentType>();
  useEffect(() => {
    if (Notices) return;
    const read = () => {
      import("./notices").then(
        (module) => setNotices(() => module.Notices),
        // Tried again with the next notice.
        () => undefined,
      );
    };
    if (any) return read();
    const quiet = requestIdleCallback(read);
    return () => cancelIdleCallback(quiet);
  }, [any, Notices]);
  return Notices && <Notices />;
}

export function App({ frame: Frame }: { frame: ComponentType }) {
  return (
    <>
      <GlyphSprite />
      <Frame />
      <SlotContent name="overlay" />
      <Questions />
      <NoticePlace />
      <Tooltips />
    </>
  );
}
