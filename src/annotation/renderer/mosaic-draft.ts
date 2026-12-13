import { sameBox } from '../geometry';
import { mosaicSpans } from '../mosaic';
import type { Box, Pt } from '../types';

const BAND_ROWS = 256;
const BAND_PIXELS = 1_000_000;
const FRAME_BUDGET_MS = 8;

export interface DraftPatch {
  readonly box: Box;
  readonly pixels: ImageData;
}

export interface DraftPicture {
  readonly box: Box;
  readonly patch: DraftPatch | null;
  readonly done: boolean;
}

export type ComposeBand = (band: Box, box: Box) => Uint8ClampedArray<ArrayBuffer>;

interface Wanted {
  box: Box;
  block: number;
}

interface Work extends Wanted {
  bands: readonly Box[];
  ready: number;
  pixels: ImageData;
  bandPixels: number;
}

const nothing: Box = Object.freeze({ x: 0, y: 0, width: 0, height: 0 });

function sameWanted(a: Wanted | null, b: Wanted | null): boolean {
  return a !== null && b !== null && a.block === b.block && sameBox(a.box, b.box);
}

function bandsOf({ box, block }: Wanted, bandPixels: number): Box[] {
  const { x, y, width, height } = box;
  const limit = Math.min(BAND_ROWS, Math.floor(bandPixels / width));
  const bands: Box[] = [];
  for (const { from, to } of mosaicSpans(y, height, block, y + height)) {
    const band = bands.at(-1);
    if (band && to - band.y <= limit) band.height = to - band.y;
    else bands.push({ x, y: from, width, height: to - from });
  }
  return bands;
}

function begin(wanted: Wanted, bandPixels: number): Work {
  const { width, height } = wanted.box;
  return {
    ...wanted,
    bands: bandsOf(wanted, bandPixels),
    ready: 0,
    pixels: new ImageData(width, height),
    bandPixels: 0,
  };
}

export class MosaicDraft {
  private readonly compose: ComposeBand;
  private readonly budgetMs: number;
  private readonly now: () => number;
  private wanted: Wanted | null = null;
  private work: Work | null = null;
  private finished: (Wanted & { patch: DraftPatch }) | null = null;
  private moving = false;
  private restarted = false;
  private bandPixels = BAND_PIXELS;

  constructor(
    compose: ComposeBand,
    budgetMs = FRAME_BUDGET_MS,
    now: () => number = () => performance.now(),
  ) {
    this.compose = compose;
    this.budgetMs = budgetMs;
    this.now = now;
  }

  want(box: Box, block = 1): void {
    const wanted = { box, block };
    this.moving ||= !sameWanted(wanted, this.wanted);
    this.wanted = wanted;
  }

  step(): DraftPicture {
    const startedAt = this.now();
    if (this.lagsBehind) {
      this.work = null;
      this.restarted = true;
    }
    this.moving = false;
    while (!this.done) {
      this.advance();
      if (this.now() - startedAt >= this.budgetMs) break;
    }
    return {
      box: this.wanted?.box ?? nothing,
      patch: this.finished?.patch ?? null,
      done: this.done,
    };
  }

  cancel(): void {
    this.wanted = null;
    this.work = null;
    this.finished = null;
    this.restarted = false;
  }

  private get done(): boolean {
    return !this.work && (!this.wanted || sameWanted(this.finished, this.wanted));
  }

  private get lagsBehind(): boolean {
    const { moving, restarted, wanted, work } = this;
    if (!work || moving || restarted || sameWanted(work, wanted)) return false;
    return work.ready * 2 < work.bands.length;
  }

  private advance(): void {
    const { wanted } = this;
    if (!wanted) return;
    this.work ??= begin(wanted, this.bandPixels);
    const { work } = this;
    const { bands, block, box, pixels } = work;
    const band = bands[work.ready] as Box;
    const startedAt = this.now();
    pixels.data.set(this.compose(band, box), (band.y - box.y) * box.width * 4);
    work.bandPixels = Math.max(work.bandPixels, this.affordable(band, this.now() - startedAt));
    work.ready += 1;
    if (work.ready < bands.length) return;
    this.finished = { box, block, patch: { box, pixels } };
    this.work = null;
    this.restarted = false;
    this.bandPixels = work.bandPixels;
  }

  private affordable({ width, height }: Box, tookMs: number): number {
    if (tookMs <= 0) return BAND_PIXELS;
    return Math.min(BAND_PIXELS, (width * height * this.budgetMs) / tookMs);
  }
}

export function withMargin({ x, y, width, height }: Box): Box {
  return { x: x - 1, y: y - 1, width: width + 2, height: height + 2 };
}

export function draftCover(box: Box, zoom: number, offset: Pt, ratio: number): Box {
  const { x, y, width, height } = withMargin(box);
  const left = Math.floor((x * zoom + offset.x) * ratio);
  const top = Math.floor((y * zoom + offset.y) * ratio);
  const right = Math.ceil(((x + width) * zoom + offset.x) * ratio);
  const bottom = Math.ceil(((y + height) * zoom + offset.y) * ratio);
  return { x: left, y: top, width: right - left, height: bottom - top };
}
