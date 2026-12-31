// The tags of items, beside the button that opened them, or where a command was started.
import { type Anchor, Popover } from "@goodfiles/kit";
import { useText } from "../../core/environment";
import { hasGoneOn } from "../operations/attention";
import { placeOfCurrent } from "../operations/place";
import { type Chosen, selectedPaths } from "../operations/selected";
import type { TagItem } from "./items/layout";
import { useOpened } from "./opened";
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

export interface ForMenu {
  of: Chosen;
  /** Among the items of a tag. */
  tagged: readonly TagItem[];
}

/** For what is selected in the folder, or among the items of a tag. */
export async function openTagMenu({ of, tagged }: ForMenu): Promise<void> {
  const isTagged = tagged.length > 0;
  const anchor = isTagged ? (document.activeElement ?? document.body) : placeOfCurrent();
  const paths = isTagged ? tagged.map(({ path }) => path) : await selectedPaths(of);
  // The next key would choose a tag.
  if (paths.length === 0 || hasGoneOn(of.since)) return;
  useOpened.setState(({ opened }) => ({
    opened: { paths, anchor, count: (opened?.count ?? 0) + 1 },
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
