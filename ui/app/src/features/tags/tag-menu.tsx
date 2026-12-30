// The tags of items, beside the button that opened them, or where a command was started.
import { type Anchor, Popover } from "@goodfiles/kit";
import { create } from "zustand";
import { useText } from "../../core/environment";
import { placeOfCurrent } from "../operations/place";
import { selectedEntries } from "../operations/selected";
import { TagPicker } from "./tag-picker";

interface Props {
  paths: readonly string[];
  anchor: Anchor;
  align?: "start" | "end";
  onClose: () => void;
}

export function TagMenu({ paths, anchor, align = "start", onClose }: Props) {
  const { t } = useText();
  return (
    <Popover label={t("tags.tags")} anchor={anchor} align={align} byKey onClose={onClose}>
      {(close) => <TagPicker paths={paths} onClose={close} />}
    </Popover>
  );
}

interface Opened extends Pick<Props, "paths" | "anchor"> {
  /** Another one for each time. */
  count: number;
}
const useOpened = create<{ opened: Opened | null }>(() => ({ opened: null }));

/** For what is selected in the folder on screen. */
export function openTagMenu(): void {
  const paths = selectedEntries().map(({ path }) => path);
  if (paths.length === 0) return;
  useOpened.setState(({ opened }) => ({
    opened: { paths, anchor: placeOfCurrent(), count: (opened?.count ?? 0) + 1 },
  }));
}

export function OpenedTagMenu() {
  const opened = useOpened((state) => state.opened);
  if (!opened) return null;
  const close = () => {
    if (useOpened.getState().opened === opened) useOpened.setState({ opened: null });
  };
  return <TagMenu key={opened.count} paths={opened.paths} anchor={opened.anchor} onClose={close} />;
}
