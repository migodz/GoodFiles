/**
 * A name as it stands in a path that is sent to the host. Windows allows names with unpaired
 * surrogates, which JSON cannot carry; crates/contracts/src/path.rs says how they are written.
 * Add names to a path, to an `ItemRef` or to a navigation place only through this function.
 */
export const nameInPath = (name: string): string =>
  name.replace(/\p{Surrogate}/gu, (unit) => `<${unit.charCodeAt(0).toString(16).toUpperCase()}>`);
