import strip from "./samples.jpg";
import css from "./samples.module.css";

/** Side by side in `samples.jpg`, each 96 × 64 between two pixels of its own edges. */
const names = [
  "lake",
  "dawn",
  "mist",
  "fjord",
  "sunset",
  "peak",
  "boats",
  "snow",
  "beam",
  "road",
] as const;
const WIDTH = 96;
const HEIGHT = 64;
const EDGE = 2;
const CELL = WIDTH + 2 * EDGE;

interface Props {
  name: (typeof names)[number];
  width: number;
  height: number;
}

/** A small sample photo that comes with the application. It fills its box from the middle. */
export function Sample({ name, width, height }: Props) {
  const scale = Math.max(width / WIDTH, height / HEIGHT);
  const x = (names.indexOf(name) * CELL + EDGE) * scale + (WIDTH * scale - width) / 2;
  const y = (HEIGHT * scale - height) / 2;
  return (
    <span
      aria-hidden="true"
      className={css.sample}
      style={{
        width,
        height,
        backgroundImage: `url(${strip})`,
        backgroundSize: `${names.length * CELL * scale}px ${HEIGHT * scale}px`,
        backgroundPosition: `${-x}px ${-y}px`,
      }}
    />
  );
}
