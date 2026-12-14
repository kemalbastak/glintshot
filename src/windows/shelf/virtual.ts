export type ItemSize = number | readonly number[];

export interface Span {
  start: number;
  end: number;
}

export interface VirtualInput {
  offset: number;
  viewport: number;
  itemSize: ItemSize;
  gap: number;
  count: number;
  overscan: number;
}

export interface VirtualWindow {
  first: number;
  last: number;
  before: number;
  after: number;
}

export function startsOf(sizes: readonly number[], gap: number): number[] {
  const starts = [0];
  let start = 0;
  for (const size of sizes) starts.push((start += size + gap));
  return starts;
}

function startOf(index: number, itemSize: ItemSize, gap: number): number {
  return typeof itemSize === 'number' ? index * (itemSize + gap) : (itemSize[index] ?? 0);
}

export function spanOf(index: number, itemSize: ItemSize, gap: number): Span {
  return {
    start: startOf(index, itemSize, gap),
    end: startOf(index + 1, itemSize, gap) - gap,
  };
}

function firstIndex(count: number, holds: (index: number) => boolean): number {
  let low = 0;
  let high = count;
  while (low < high) {
    const middle = (low + high) >> 1;
    if (holds(middle)) high = middle;
    else low = middle + 1;
  }
  return low;
}

export function windowOf(input: VirtualInput): VirtualWindow {
  const { offset, viewport, itemSize, gap, count, overscan } = input;
  if (count === 0) return { first: 0, last: -1, before: 0, after: 0 };
  const span = (index: number): Span => spanOf(index, itemSize, gap);
  const seen = firstIndex(count - 1, (index) => span(index).end > offset);
  const unseen = firstIndex(count, (index) => span(index).start >= offset + viewport);
  const first = Math.max(0, seen - overscan);
  const last = Math.min(count - 1, Math.max(seen, unseen - 1) + overscan);
  return { first, last, before: span(first).start, after: span(count - 1).end - span(last).end };
}
