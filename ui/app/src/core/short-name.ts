const widthOf = (letter: string) => ((letter.codePointAt(0) ?? 0) > 0x2e7f ? 2 : 1);
const widthOfAll = (letters: readonly string[]) =>
  letters.reduce((sum, letter) => sum + widthOf(letter), 0);

/**
 * A name that is too long for its place, without its middle: the end tells versions apart and
 * shows the type, so that the extension and two letters before it always stay. `room` counts
 * letters; Chinese characters take twice as much.
 */
export function shortName(name: string, room: number): string {
  const letters = [...name];
  if (widthOfAll(letters) <= room) return name;
  const take = (from: string[], most: number) => {
    let width = 0;
    const end = from.findIndex((letter) => {
      width += widthOf(letter);
      return width > most;
    });
    return end < 0 ? from : from.slice(0, end);
  };
  const type = /..\.[^. ]{1,10}$/u.exec(name)?.[0] ?? "";
  const end = Math.max(room / 3, widthOfAll([...type]));
  const tail = take(letters.toReversed(), end).toReversed();
  return `${take(letters, room - end - 1).join("")}…${tail.join("")}`;
}
