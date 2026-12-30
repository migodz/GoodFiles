// Finds a label by what is typed, as in the menus of Windows, and Chinese labels also by the
// first letters of their pinyin. The order that the browser sorts Chinese in gives the letter,
// so this needs no dictionary.
const FIRST = "阿八嚓哒妸发旮哈讥咔垃痳拏噢妑七呥扨它穵夕丫帀";
const LETTERS = "abcdefghjklmnopqrstwxyz";

/** Characters with several readings that are common in the names of commands. */
const READINGS: Record<string, string> = { 重: "cz", 调: "dt", 长: "cz", 行: "hx", 藏: "cz" };

let collator: Intl.Collator | undefined;

function lettersOf(char: string): string {
  if (!/\p{Script=Han}/u.test(char)) return char;
  const known = READINGS[char];
  if (known) return known;
  collator ??= new Intl.Collator("zh-CN-u-co-pinyin");
  let at = 0;
  while (at < FIRST.length && collator.compare(FIRST[at] as string, char) <= 0) at++;
  return LETTERS[at - 1] ?? char;
}

/** Whether `label` starts with what was typed. Spaces do not count. */
export function startsWith(label: string, typed: string): boolean {
  const chars = [...label.toLowerCase()].filter((char) => char !== " ");
  const wanted = [...typed.toLowerCase()].filter((char) => char !== " ");
  return wanted.every((letter, index) => {
    const char = chars[index];
    return char !== undefined && (char === letter || lettersOf(char).includes(letter));
  });
}
