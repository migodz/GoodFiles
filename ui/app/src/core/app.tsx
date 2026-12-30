import { GlyphSprite } from "@goodfiles/kit";
import type { ComponentType } from "react";
import { features, type Slot } from "./feature";
import { type Place, placeOf, useActiveTab } from "./navigation";

const slotComponents = (slot: Slot) =>
  features().flatMap((feature) => {
    const Component = feature.slots?.[slot];
    return Component ? [{ id: feature.id, Component }] : [];
  });

/** Everything that features add at one position. */
export function SlotContent({ name }: { name: Slot }) {
  return slotComponents(name).map(({ id, Component }) => <Component key={id} />);
}

/** The page of the active tab. */
export function CurrentPage() {
  const tab = useActiveTab();
  const place = placeOf(tab);
  const Page = features()
    .map((f) => f.pages?.[place.kind])
    .find(Boolean) as ComponentType<{ place: Place }> | undefined;
  return Page ? <Page key={tab.id} place={place} /> : null;
}

export function App({ frame: Frame }: { frame: ComponentType }) {
  return (
    <>
      <GlyphSprite />
      <Frame />
      <SlotContent name="overlay" />
    </>
  );
}
