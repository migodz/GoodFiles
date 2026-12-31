import { Sample } from "./samples";
import css from "./view-picture.module.css";

type View = "list" | "gallery" | "columns" | "timeline";

const Line = ({ width, dim }: { width: number; dim?: boolean }) => (
  <span className={css.line} data-dim={dim} style={{ width }} />
);

/** An icon with a line for its name. */
const Item = ({ width, chosen }: { width: number; chosen?: boolean }) => (
  <span className={css.item} data-chosen={chosen}>
    <span className={css.icon} />
    <Line width={width} />
  </span>
);

/** What a folder looks like in that view, in small. The same for every folder. */
export function ViewPicture({ view }: { view: View }) {
  return (
    <span className={css.picture}>
      <span className={css[view]}>{pictures[view]}</span>
    </span>
  );
}

const gallery = ["lake", "dawn", "mist", "fjord", "sunset", "peak"] as const;

const pictures = {
  list: [58, 44, 66, 38].map((width) => (
    <span key={width} className={css.file}>
      <Item width={width} />
      <Line width={24} dim />
      <Line width={14} dim />
    </span>
  )),
  gallery: gallery.map((name) => <Sample key={name} name={name} width={43.5} height={29} />),
  columns: (
    <>
      <span className={css.column}>
        <Item width={22} />
        <Item width={16} chosen />
        <Item width={24} />
        <Item width={18} />
      </span>
      <span className={css.column}>
        <Item width={18} chosen />
        <Item width={24} />
        <Item width={14} />
      </span>
      <span className={css.column}>
        <Sample name="lake" width={37} height={34} />
      </span>
    </>
  ),
  timeline: (
    <>
      <span className={css.day}>
        <span className={css.date}>
          <Line width={18} />
        </span>
        <Sample name="sunset" width={32} height={22} />
        <Sample name="boats" width={26} height={22} />
        <Sample name="snow" width={30} height={22} />
      </span>
      <span className={css.day}>
        <span className={css.date}>
          <Line width={14} />
        </span>
        <Sample name="beam" width={26} height={22} />
        <Sample name="road" width={18} height={22} />
      </span>
    </>
  ),
};
