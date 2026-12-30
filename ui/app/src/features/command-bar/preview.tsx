// The right half of the bar: what the current item is.
import type { Preview as Media } from "@goodfiles/contracts";
import { FileGlyph, FolderArt } from "@goodfiles/kit";
import tokens from "@goodfiles/tokens/tokens.json";
import { type ReactNode, useEffect, useState } from "react";
import { call } from "../../core/bridge";
import { useText } from "../../core/environment";
import { useLocations } from "../../core/locations";
import type { FileItem, Item } from "./items";
import { fullDate, parentFolder, placeText } from "./place-text";
import css from "./preview.module.css";

export function Preview({ item }: { item: Item | undefined }) {
  return (
    <div className={css.preview}>
      {item?.kind === "file" ? <FilePreview item={item} /> : item && <About item={item} />}
    </div>
  );
}

function About({ item }: { item: Exclude<Item, FileItem> }) {
  const { t } = useText();
  const lead =
    item.kind === "history"
      ? t("command-bar.searchThis")
      : item.kind === "setting"
        ? item.page
        : null;
  return (
    <div className={css.about}>
      <h2 className={css.title}>{item.kind === "history" ? item.text : item.title}</h2>
      {lead && <p className={css.lead}>{lead}</p>}
    </div>
  );
}

const REST_MS = Number.parseInt(tokens.delay.preview, 10);
const PATIENCE_MS = Number.parseInt(tokens.delay.progress, 10);

/** What can be drawn: a picture that is ready, or none. */
interface Shown {
  path: string;
  media: Media;
  address: string | null;
}

const NONE: Media = { kind: "none" };

/** Width of a page in the well. A picture can fill the well, which is a little wider. */
const PAGE_WIDTH = 268;
const PICTURE_WIDTH = 367;

function addressOf(media: Media): string | null {
  const pixels = (width: number) => Math.ceil(width * devicePixelRatio);
  if (media.kind === "image")
    return `${media.url}?w=${pixels(Math.min(PICTURE_WIDTH, media.width))}`;
  return media.kind === "pages" ? `${media.url}/1?w=${pixels(PAGE_WIDTH)}` : null;
}

async function load(path: string): Promise<Shown> {
  const media = await call("media.preview", { item: { kind: "path", path } }).catch(() => NONE);
  const address = addressOf(media);
  if (!address) return { path, media, address };
  const picture = new Image();
  picture.src = address;
  // Drawn only when it is complete, so that nothing flashes.
  const ready = await picture.decode().then(
    () => true,
    () => false,
  );
  return { path, media, address: ready ? address : null };
}

/**
 * The preview of a file, once the user has stayed on it for a moment. Until then the one before
 * stays, and `late` says that this takes long enough to show that it is not ready.
 */
function useMedia(path: string): { shown: Shown | null; late: boolean } {
  const [shown, setShown] = useState<Shown | null>(null);
  const [late, setLate] = useState<string | null>(null);
  useEffect(() => {
    let left = false;
    const rest = setTimeout(async () => {
      const next = await load(path);
      if (!left) setShown(next);
    }, REST_MS);
    const patience = setTimeout(() => setLate(path), PATIENCE_MS);
    return () => {
      left = true;
      clearTimeout(rest);
      clearTimeout(patience);
    };
  }, [path]);
  return { shown, late: late === path && shown?.path !== path };
}

function FilePreview({ item }: { item: FileItem }) {
  const text = useText();
  const { t, bytes } = text;
  const locations = useLocations((state) => state.items);
  const { path, name, type, size, modifiedMs } = item;
  const { shown, late } = useMedia(path);
  const media = shown?.path === path ? shown.media : null;
  const folder = parentFolder(path);
  return (
    <>
      <div className={css.well} data-old={(shown !== null && !media && !late) || undefined}>
        <Drawing shown={late ? null : shown} late={late} item={item} />
      </div>
      <div className={css.about}>
        <h2 className={css.title}>{name}</h2>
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
          {media?.kind === "folder" && (
            <Detail name={t("command-bar.contents")}>
              {t("command-bar.itemsSize", { count: media.items, size: bytes(media.bytes) })}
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

function Drawing({ shown, late, item }: { shown: Shown | null; late: boolean; item: FileItem }) {
  if (item.type === "folder") return <FolderArt />;
  if (late) return <span className={css.waiting} />;
  if (!shown) return null;
  const { address, media, path } = shown;
  if (!address) return path === item.path && <FileGlyph kind={item.type} size={96} />;
  return (
    <img
      className={media.kind === "pages" ? css.page : css.picture}
      src={address}
      alt=""
      draggable={false}
    />
  );
}
