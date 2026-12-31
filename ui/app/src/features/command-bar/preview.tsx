// The right half of the bar: what the current item is.
import type { FileKind, ItemRef, Preview as Media } from "@goodfiles/contracts";
import { FileGlyph, FolderArt } from "@goodfiles/kit";
import tokens from "@goodfiles/tokens/tokens.json";
import { type ReactNode, useEffect, useLayoutEffect, useRef, useState } from "react";
import { call } from "../../core/bridge";
import { useText } from "../../core/environment";
import { useLocations } from "../../core/locations";
import { askUntil } from "../../core/requests";
import type { ActionItem, FileItem, Item } from "./items";
import { pictureAsked, pictureSettled, releasePictures } from "./pictures";
import { fullDate, parentFolder, placeText, shortName } from "./place-text";
import css from "./preview.module.css";
import { useCommandBar } from "./store";

/** `open`: closed, the bar loads nothing any more. */
export function Preview({ item, open }: { item: Item | undefined; open: boolean }) {
  return (
    <div className={css.preview}>
      {item?.kind === "file" ? (
        <FilePreview item={item} open={open} />
      ) : (
        item && item.kind !== "action" && <About item={item} />
      )}
    </div>
  );
}

function About({ item }: { item: Exclude<Item, FileItem | ActionItem> }) {
  const { t } = useText();
  const contents = useCommandBar((bar) => bar.contents);
  const lead =
    item.kind === "history"
      ? t(contents ? "command-bar.searchThisContents" : "command-bar.searchThis")
      : item.kind === "setting"
        ? item.page
        : null;
  return (
    <div className={css.about}>
      <Title name={item.kind === "history" ? item.text : item.title} />
      {lead && <p className={css.lead}>{lead}</p>}
    </div>
  );
}

const REST_MS = Number.parseInt(tokens.delay.preview, 10);
const PATIENCE_MS = Number.parseInt(tokens.delay.progress, 10);

/** What can be drawn: a picture that is ready, or none. */
interface Shown {
  path: string;
  type: FileKind;
  media: Media;
  address: string | null;
  /** Of a folder, once everything inside is counted. */
  contents?: { items: number; bytes: number } | undefined;
}

const NONE: Media = { kind: "none" };

/** Width of a page in the well. A picture can fill the well, which is a little wider. */
const PAGE_WIDTH = 268;
const PICTURE_WIDTH = 367;

function addressOf(media: Media, page: number): string | null {
  const pixels = (width: number) => Math.ceil(width * devicePixelRatio);
  if (media.kind === "image")
    return `${media.url}?w=${pixels(Math.min(PICTURE_WIDTH, media.width))}`;
  if (media.kind !== "pages") return null;
  return `${media.url}/${Math.min(page, media.sizes.length)}?w=${pixels(PAGE_WIDTH)}`;
}

async function measure(item: ItemRef, left: AbortSignal): Promise<Shown["contents"]> {
  const sums = await askUntil(
    left,
    (measure) => call("browse.measure", { measure, items: [item] }),
    (measure) => call("browse.stopMeasure", { measure }),
  ).catch(() => null);
  return sums ? { items: sums.files + sums.folders, bytes: sums.bytes } : undefined;
}

/** `null` once nobody waits for it any more. */
async function load({ path, type, excerpt }: FileItem, left: AbortSignal): Promise<Shown | null> {
  const item: ItemRef = { kind: "path", path };
  if (type === "folder") {
    const contents = await measure(item, left);
    return left.aborted ? null : { path, type, media: NONE, address: null, contents };
  }
  const media = await askUntil(
    left,
    (request) => call("media.preview", { item, request }),
    (request) => call("media.cancelPreview", { request }),
  ).then(
    ({ preview }) => preview,
    () => NONE,
  );
  if (left.aborted) return null;
  // The page that the passage is on.
  const address = addressOf(media, excerpt?.page ?? 1);
  if (!address) return { path, type, media, address };
  const picture = new Image();
  pictureAsked(address);
  left.addEventListener("abort", () => releasePictures([address]));
  picture.src = address;
  // Drawn only when it is complete, so that nothing flashes.
  const ready = await picture.decode().then(
    () => true,
    () => false,
  );
  pictureSettled(address);
  return left.aborted ? null : { path, type, media, address: ready ? address : null };
}

/**
 * The preview of a file, once the user has stayed on it for a moment. Until then the one before
 * stays, and `late` says that this takes long enough to show that it is not ready.
 */
function useMedia(item: FileItem, open: boolean): { shown: Shown | null; late: boolean } {
  const [shown, setShown] = useState<Shown | null>(null);
  const [late, setLate] = useState(false);
  const { path, type } = item;
  const page = item.excerpt?.page;
  // biome-ignore lint/correctness/useExhaustiveDependencies: the other properties change nothing
  useEffect(() => {
    if (!open) return;
    const leaving = new AbortController();
    // A folder looks the same before its contents are known.
    if (type === "folder") setShown({ path, type, media: NONE, address: null });
    const patience = setTimeout(() => setLate(true), PATIENCE_MS);
    const rest = setTimeout(async () => {
      const next = await load(item, leaving.signal);
      if (!next) return;
      clearTimeout(patience);
      setLate(false);
      setShown(next);
    }, REST_MS);
    return () => {
      leaving.abort();
      clearTimeout(rest);
      clearTimeout(patience);
      setLate(false);
    };
  }, [path, type, page, open]);
  return { shown, late };
}

/** Over two lines. A name that needs more loses its middle, not its end. */
function Title({ name }: { name: string }) {
  const title = useRef<HTMLHeadingElement>(null);
  useLayoutEffect(() => {
    const element = title.current;
    if (!element) return;
    // Before it is drawn, and again when the window becomes wider or narrower.
    const observer = new ResizeObserver(() => {
      element.textContent = name;
      for (let room = 80; room > 20 && element.scrollHeight > element.clientHeight; room -= 6) {
        element.textContent = shortName(name, room);
      }
    });
    observer.observe(element);
    return () => observer.disconnect();
  }, [name]);
  return (
    <h2 ref={title} className={css.title} title={name}>
      {name}
    </h2>
  );
}

function FilePreview({ item, open }: { item: FileItem; open: boolean }) {
  const text = useText();
  const { t, bytes } = text;
  const locations = useLocations((state) => state.items);
  const { path, name, type, size, modifiedMs } = item;
  const { shown, late } = useMedia(item, open);
  const media = shown?.path === path ? shown.media : null;
  const contents = shown?.path === path ? shown.contents : null;
  // A folder is drawn at once, and in the same place, so that it can also fade like the others.
  const drawn = type === "folder" ? { type, media: NONE, address: null } : shown;
  const state = type === "folder" || media ? "ready" : late ? "waiting" : "old";
  const folder = parentFolder(path);
  return (
    <>
      <div className={css.well} data-preview={state}>
        {state === "waiting" ? <span className={css.waiting} /> : drawn && <Drawing {...drawn} />}
      </div>
      <div className={css.about}>
        <Title name={name} />
        <dl className={css.details}>
          {folder && (
            <Detail name={t("command-bar.location")} title={folder}>
              {placeText(folder, locations)}
            </Detail>
          )}
          {modifiedMs !== null && (
            <Detail name={t("command-bar.modified")}>{fullDate(new Date(modifiedMs), text)}</Detail>
          )}
          {type !== "folder" && size !== null && (
            <Detail name={t("command-bar.size")}>{bytes(size)}</Detail>
          )}
          {contents && (
            <Detail name={t("command-bar.contents")}>
              {t("command-bar.itemsSize", { count: contents.items, size: bytes(contents.bytes) })}
            </Detail>
          )}
        </dl>
      </div>
    </>
  );
}

function Detail(props: { name: string; title?: string; children: ReactNode }) {
  const { name, title, children } = props;
  return (
    <div className={css.detail}>
      <dt>{name}</dt>
      <dd title={title}>{children}</dd>
    </div>
  );
}

function Drawing({ type, media, address }: Omit<Shown, "path">) {
  if (type === "folder") {
    return (
      <span className={css.folder}>
        <FolderArt />
      </span>
    );
  }
  if (!address) return <FileGlyph kind={type} size={96} />;
  return (
    <img
      className={media.kind === "pages" ? css.page : css.picture}
      src={address}
      alt=""
      draggable={false}
    />
  );
}
