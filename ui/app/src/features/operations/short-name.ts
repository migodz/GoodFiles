/** Long names lose their middle, so that the end of the sentence stays in sight. */
export function shortName(name: string): string {
  const letters = [...name];
  if (letters.length <= 48) return name;
  return `${letters.slice(0, 30).join("")}…${letters.slice(-16).join("")}`;
}
