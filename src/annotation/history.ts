export class History<T> {
  private readonly cap: number;
  private past: T[] = [];
  private future: T[] = [];
  private value: T;

  constructor(initial: T, cap = 200) {
    if (!Number.isInteger(cap) || cap < 1) throw new RangeError(`history cap ${cap}`);
    this.cap = cap;
    this.value = initial;
  }

  get current(): T {
    return this.value;
  }

  get canUndo(): boolean {
    return this.past.length > 0;
  }

  get canRedo(): boolean {
    return this.future.length > 0;
  }

  get depth(): number {
    return this.past.length;
  }

  get reachable(): readonly T[] {
    return [...this.past, this.value, ...this.future];
  }

  push(next: T): void {
    this.past.push(this.value);
    if (this.past.length > this.cap) this.past.shift();
    this.value = next;
    this.future = [];
  }

  undo(): T | null {
    if (this.past.length === 0) return null;
    const previous = this.past.pop() as T;
    this.future.push(this.value);
    this.value = previous;
    return previous;
  }

  redo(): T | null {
    if (this.future.length === 0) return null;
    const next = this.future.pop() as T;
    this.past.push(this.value);
    this.value = next;
    return next;
  }

  reset(value: T): void {
    this.past = [];
    this.future = [];
    this.value = value;
  }
}
