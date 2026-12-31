import { useSheet } from "./store";

/** Empty until the list is opened for the first time. */
export function SheetHost() {
  const Sheet = useSheet((state) => state.Sheet);
  return Sheet && <Sheet />;
}
