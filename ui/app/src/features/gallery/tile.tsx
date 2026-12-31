// One item of the gallery: a picture up to its edges, a file on a plate, or a folder.
import { Attribute, type Listing, type VisualInfo } from "@goodfiles/contracts";
import { FileGlyph, FileName, tip } from "@goodfiles/kit";
import { CheckCircle, WarningCircle } from "@phosphor-icons/react";
import { memo, useState } from "react";
import { useText } from "../../core/environment";
import { itemProps } from "../folder/items";
import { FOLDER_HEIGHT, NAME_HEIGHT } from "./layout";
import { Picture } from "./picture";
import css from "./tile.module.css";
import type { Entry } from "./visuals";

/** Space around a picture on its plate, on both sides together. */
const PLATE = { across: 36, high: 24 };
/** On narrower ones, the bar has no room for a name. */
const LEAST_FOR_BAR = 150;

interface Props {
  listing: Listing;
  row: number;
  /** Drawn again when it changes; the tile reads its entry itself. */
  version: number;
  x: number;
  y: number;
  width: number;
  height: number;
  look: "picture" | "file" | "folder";
  /** `undefined` until it is known. */
  info: VisualInfo | undefined;
  current: boolean;
  selected: boolean;
  /** One of several selected items. */
  many: boolean;
  /** Shows the bar with the name. */
  bar: boolean;
  again: (id: number) => void;
}

export const Tile = memo(function Tile(props: Props) {
  const { listing, row, x, y, width, height, look, info, current, selected, many, bar } = props;
  const { bytes } = useText();
  const entry = listing.entryAt(row);
  if (!entry) return null;
  const { id, name, extension, kind } = entry;
  const plate =
    look === "picture" ? height : look === "folder" ? FOLDER_HEIGHT : height - NAME_HEIGHT;
  // Folders among the files look like them.
  const folder = kind === "folder" && look === "folder";
  return (
    <div
      {...itemProps(row, { current, selected })}
      role="option"
      aria-label={name}
      aria-posinset={row + 1}
      aria-setsize={listing.rows}
      data-row={row}
      className={css.tile}
      style={{ transform: `translate(${x}px, ${y}px)`, width, height }}
    >
      <div className={css.plate} data-look={look} style={{ height: plate }}>
        {folder ? (
          <FolderShape width={width} />
        ) : (
          <Content
            key={id}
            entry={entry}
            info={info}
            width={width}
            height={plate}
            whole={look === "file"}
            named={look === "picture"}
            again={props.again}
          />
        )}
        {many && (
          <span data-check className={css.check}>
            <CheckCircle size={20} weight="fill" aria-hidden />
          </span>
        )}
        {bar && width >= LEAST_FOR_BAR && (
          <span className={css.bar}>
            <FileName name={name} extension={extension} />
          </span>
        )}
      </div>
      {look !== "picture" && (
        <span className={css.line}>
          <FileName name={name} extension={extension} />
          {entry.size !== null && !folder && <span className={css.size}>{bytes(entry.size)}</span>}
        </span>
      )}
    </div>
  );
});

interface ContentProps {
  entry: Entry;
  info: VisualInfo | undefined;
  width: number;
  height: number;
  whole: boolean;
  /** The name is written below the icon when there is no picture. */
  named: boolean;
  again: (id: number) => void;
}

/** The picture of a file and, until it is there or when there is none, the icon of its type. */
function Content({ entry, info, width, height, whole, named, again }: ContentProps) {
  const { t } = useText();
  const [failed, setFailed] = useState(false);
  const { id, kind, name, extension, attributes } = entry;
  // Pictures stand on paper, only films go up to the edges.
  const paper = whole && kind !== "video";
  const place = paper && info ? fit(info, width - PLATE.across, height - PLATE.high) : null;
  const image = kind === "image";
  /** There is nothing to wait for. */
  const without = info?.url === null || failed;
  // Of a file that is only in the cloud, there is often no picture at hand.
  const broken = failed || (image && without && !(attributes & Attribute.cloudOnly));
  return (
    <>
      {info?.url && (
        <Picture
          info={info}
          width={place?.width ?? width}
          height={place?.height ?? height}
          whole={place !== null}
          again={() => again(id)}
          failed={() => setFailed(true)}
        />
      )}
      <span data-stand className={css.stand}>
        <span className={css.glyph}>
          <FileGlyph kind={kind} size={image && !whole ? 24 : 48} />
          {broken && !whole && (
            <span className={css.warning} {...tip(t("gallery.pictureFailed"))}>
              <WarningCircle size={14} aria-hidden />
            </span>
          )}
        </span>
        {without && named && width >= LEAST_FOR_BAR && (
          <FileName name={name} extension={extension} />
        )}
      </span>
    </>
  );
}

/** Complete, in the middle, and not larger than it is. */
export function fit(info: VisualInfo, width: number, height: number) {
  if (info.width === 0 || info.height === 0) return { width, height };
  const most = info.approximate ? Number.POSITIVE_INFINITY : 1 / devicePixelRatio;
  const share = Math.min(width / info.width, height / info.height, most);
  return { width: Math.round(info.width * share), height: Math.round(info.height * share) };
}

/** Outline of the back with its tab, in the proportions of the design. */
function outline(width: number, height: number, radius: number): string {
  const r = radius;
  const [tab, slope, down] = [width * 0.32, width * 0.425, 12];
  return `path("M0 ${r}Q0 0 ${r} 0H${tab}C${tab + 13} 0 ${slope - 13} ${down} ${slope} ${down}H${width - r}Q${width} ${down} ${width} ${down + r}V${height - r}Q${width} ${height} ${width - r} ${height}H${r}Q0 ${height} 0 ${height - r}Z")`;
}

function FolderShape({ width }: { width: number }) {
  const radius = Math.round(width * 0.066 * 10) / 10;
  return (
    <span className={css.folder} style={{ "--corner": `${radius}px` }}>
      <span className={css.back} style={{ clipPath: outline(width, FOLDER_HEIGHT, radius) }} />
      <span className={css.front} />
    </span>
  );
}
