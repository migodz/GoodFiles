// Which entries are selected. Entry numbers stay with their files while a folder is open, so
// a selection survives sorting, filtering and refreshing. One bit of memory per entry keeps
// selecting everything in a large folder instant.

export class Selection {
  static readonly none = new Selection(new Uint8Array(), 0);

  readonly size: number;
  readonly #marks: Uint8Array;

  private constructor(marks: Uint8Array, size: number) {
    this.#marks = marks;
    this.size = size;
  }

  static of(ids: Iterable<number>): Selection {
    return Selection.none.with(ids);
  }

  has(id: number): boolean {
    return this.#marks[id] === 1;
  }

  with(ids: Iterable<number>): Selection {
    const list = ids instanceof Uint32Array ? ids : Uint32Array.from(ids);
    let end = this.#marks.length;
    for (const id of list) end = Math.max(end, id + 1);
    const marks = new Uint8Array(end);
    marks.set(this.#marks);
    let { size } = this;
    for (const id of list) {
      if (marks[id] === 0) size++;
      marks[id] = 1;
    }
    return new Selection(marks, size);
  }

  toggled(id: number): Selection {
    if (!this.has(id)) return this.with([id]);
    const marks = this.#marks.slice();
    marks[id] = 0;
    return new Selection(marks, this.size - 1);
  }

  /** Leaves out entries that are no longer shown. */
  within(ids: Uint32Array): Selection {
    if (this.size === 0) return this;
    const kept = ids.filter((id) => this.has(id));
    return kept.length === this.size ? this : Selection.of(kept);
  }

  /** Entry numbers in the order of `ids`, usually the rows on screen. */
  in(ids: Uint32Array): Uint32Array {
    return ids.filter((id) => this.has(id));
  }
}
