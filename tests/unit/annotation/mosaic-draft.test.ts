import { describe, expect, it } from 'vitest';
import { MosaicDraft, draftCover } from '../../../src/annotation/renderer/mosaic-draft';
import type { Box } from '../../../src/annotation';
import { boxOf } from '../../setup/shapes';

function drafting({ budgetMs = 8, bandMs = 0, rowMs = 0 } = {}) {
  const bands: Box[] = [];
  const boxes: Box[] = [];
  let clock = 0;
  const draft = new MosaicDraft(
    (band, box) => {
      bands.push(band);
      boxes.push(box);
      clock += bandMs + rowMs * band.height;
      return new Uint8ClampedArray(band.width * band.height * 4).fill(bands.length);
    },
    budgetMs,
    () => clock,
  );
  return { draft, bands, boxes };
}

const heights = (bands: readonly Box[]): number[] => bands.map(({ height }) => height);

describe('MosaicDraft', () => {
  it.each<[string, Box, number, number[]]>([
    ['as many whole cell rows as fit in 256 rows', boxOf(5, 7, 10, 600), 24, [240, 240, 120]],
    ['256 rows when the cells divide them', boxOf(0, 0, 10, 600), 32, [256, 256, 88]],
    ['at most 1 MP', boxOf(0, 0, 5000, 450), 24, [192, 192, 66]],
    ['one cell row that is larger than 1 MP', boxOf(0, 0, 20_000, 180), 60, [60, 60, 60]],
    ['the last row merged with its neighbour', boxOf(0, 0, 10, 250), 24, [250]],
  ])('takes %s', (_name, box, block, expected) => {
    const { draft, bands } = drafting({ bandMs: 100 });
    draft.want(box, block);
    while (!draft.step().done);
    expect(heights(bands)).toEqual(expected);
    let top = box.y;
    for (const band of bands) {
      expect(band).toEqual({ ...box, y: top, height: band.height });
      top += band.height;
    }
  });

  it('starts bands for 8 ms and leaves the rest for the next frame', () => {
    const { draft, bands } = drafting({ bandMs: 3 });
    draft.want(boxOf(0, 0, 10, 1024), 32);
    expect(draft.step()).toMatchObject({ patch: null, done: false });
    expect(bands).toHaveLength(3);
    const { patch, done } = draft.step();
    expect(bands).toHaveLength(4);
    expect(done).toBe(true);
    expect(patch?.box).toEqual(boxOf(0, 0, 10, 1024));
  });

  it('works on one band in a frame when the band alone takes the whole budget', () => {
    const { draft, bands } = drafting({ bandMs: 8 });
    draft.want(boxOf(0, 0, 10, 1024), 32);
    draft.step();
    expect(bands).toHaveLength(1);
  });

  it('cuts the next box into bands that fit in 8 ms when the bands of this one took longer', () => {
    const { draft, bands } = drafting({ rowMs: 0.125 });
    draft.want(boxOf(0, 0, 10, 500), 20);
    while (!draft.step().done);
    expect(heights(bands.splice(0))).toEqual([240, 240, 20]);
    draft.want(boxOf(0, 0, 10, 180), 20);
    while (!draft.step().done);
    expect(heights(bands.splice(0))).toEqual([60, 60, 60]);
    draft.want(boxOf(0, 0, 10, 250), 100);
    while (!draft.step().done);
    expect(heights(bands)).toEqual([100, 150]);
  });

  it('puts every band in its place of the patch', () => {
    const { draft } = drafting();
    draft.want(boxOf(3, 5, 2, 300), 32);
    const { pixels } = draft.step().patch ?? {};
    expect([pixels?.width, pixels?.height]).toEqual([2, 300]);
    const row = (y: number): number[] => [...(pixels?.data.subarray(y * 8, y * 8 + 8) ?? [])];
    expect([row(0), row(255), row(256), row(299)].map((values) => new Set(values))).toEqual(
      [1, 1, 2, 2].map((value) => new Set([value])),
    );
  });

  it('keeps the older patch until the box in work is complete, then takes the newest box', () => {
    const { draft, boxes } = drafting({ bandMs: 8 });
    const [first, second, skipped, newest] = [300, 310, 320, 330].map((h) => boxOf(0, 0, 10, h));
    draft.want(first as Box, 32);
    draft.step();
    expect(draft.step().patch?.box).toEqual(first);
    draft.want(second as Box, 32);
    expect(draft.step()).toMatchObject({ box: second, patch: { box: first }, done: false });
    draft.want(skipped as Box, 32);
    draft.want(newest as Box, 32);
    expect(draft.step()).toMatchObject({ box: newest, patch: { box: second }, done: false });
    draft.step();
    expect(draft.step()).toMatchObject({ box: newest, patch: { box: newest }, done: true });
    expect(boxes).not.toContainEqual(skipped);
  });

  it('leaves a box that has just begun for the newest one when the pointer rests, once per patch', () => {
    const { draft, boxes } = drafting({ bandMs: 8 });
    const [first, second, third] = [2000, 2010, 2020].map((h) => boxOf(0, 0, 10, h)) as [
      Box,
      Box,
      Box,
    ];
    draft.want(first, 32);
    draft.step();
    draft.want(second, 32);
    draft.step();
    draft.step();
    expect(boxes).toEqual([first, first, second]);
    draft.want(third, 32);
    draft.step();
    draft.step();
    expect(boxes.slice(3)).toEqual([second, second]);
    while (!draft.step().patch);
    expect(draft.step()).toMatchObject({ box: third, patch: { box: second } });
  });

  it('finishes a box that is half done before it takes the newest one', () => {
    const { draft, boxes } = drafting({ bandMs: 8 });
    const [first, second] = [1000, 1010].map((h) => boxOf(0, 0, 10, h)) as [Box, Box];
    draft.want(first, 32);
    draft.step();
    draft.step();
    draft.want(second, 32);
    draft.step();
    expect(draft.step().patch?.box).toEqual(first);
    expect(boxes).not.toContainEqual(second);
  });

  it('computes a finished box only once', () => {
    const { draft, bands } = drafting();
    draft.want(boxOf(0, 0, 10, 40), 10);
    const { patch } = draft.step();
    draft.want(boxOf(0, 0, 10, 40), 10);
    expect(draft.step().patch).toBe(patch);
    expect(bands).toHaveLength(1);
  });

  it('computes nothing after it is cancelled and drops the patch', () => {
    const { draft, bands } = drafting({ bandMs: 8 });
    draft.want(boxOf(0, 0, 10, 40), 10);
    draft.step();
    draft.want(boxOf(0, 0, 10, 1024), 32);
    draft.step();
    draft.cancel();
    expect(draft.step()).toMatchObject({ patch: null, done: true });
    expect(bands).toHaveLength(2);
  });
});

describe('draftCover', () => {
  it.each<[string, Box, [number, { x: number; y: number }, number], Box]>([
    [
      'one image pixel on each side',
      boxOf(10, 20, 30, 40),
      [1, { x: 0, y: 0 }, 1],
      boxOf(9, 19, 32, 42),
    ],
    [
      'zoom, offset and ratio',
      boxOf(10, 20, 30, 40),
      [2, { x: 3, y: -5 }, 2],
      boxOf(42, 66, 128, 168),
    ],
    [
      'rounding outward',
      boxOf(10, 20, 30, 40),
      [0.33, { x: 0.5, y: 0.5 }, 1.25],
      boxOf(4, 8, 14, 18),
    ],
    [
      'a box under one device pixel',
      boxOf(64, 64, 1, 1),
      [1 / 64, { x: 0, y: 0 }, 1],
      boxOf(0, 0, 2, 2),
    ],
  ])('maps the box with %s', (_name, box, [zoom, offset, ratio], expected) => {
    expect(draftCover(box, zoom, offset, ratio)).toEqual(expected);
  });
});
