import { describe, expect, it } from 'vitest';
import {
  HIGHLIGHTER,
  PALETTE,
  arrowHeadPx,
  highlighterPx,
  isHexColor,
  mosaicBlock,
  stepRadius,
  strokePtOf,
  textFontPx,
  withStroke,
} from '../../../src/annotation/style';
import {
  clampPt,
  intersect,
  normalizeBox,
  snapAngle,
  squareBox,
} from '../../../src/annotation/geometry';
import { nodeSpec } from '../../../src/annotation/renderer/nodes';
import { createTool } from '../../../src/annotation/tools/tool';
import type { ToolContext, ToolOutcome } from '../../../src/annotation/tools/tool';
import { hitShape } from '../../../src/annotation/hit-test';
import type {
  Modifiers,
  Pt,
  ShapeDraft,
  StrokedShape,
  ToolId,
} from '../../../src/annotation/types';
import { emptyDoc } from '../../../src/annotation/document';
import { boxOf, docOf, draft as shape, measure, shapeOf } from '../../setup/shapes';

const noMods: Modifiers = { shift: false, alt: false, meta: false, ctrl: false };
const shift: Modifiers = { ...noMods, shift: true };
const ctx: ToolContext = {
  style: { color: '#4C9AFF', stroke: 4, fontSizePt: 18, mosaicIntensity: 6 },
  scale: 2,
  bounds: { x: 0, y: 0, width: 1000, height: 800 },
  frame: { x: 0, y: 0, width: 1000, height: 800 },
  doc: emptyDoc,
  selected: null,
  tolerance: 8,
  measure,
};

function drag(id: ToolId, from: Pt, to: Pt, m: Modifiers = noMods, c = ctx): ToolOutcome {
  const tool = createTool(id);
  tool.down(from, m, c);
  tool.move(to, m, c);
  return tool.up(to, m, c);
}

function committed(outcome: ToolOutcome): ShapeDraft {
  if (outcome.kind !== 'commit') throw new Error(`expected commit, got ${outcome.kind}`);
  return outcome.draft;
}

describe('style', () => {
  it('palette-exact', () => {
    expect(PALETTE).toEqual({
      gold: '#F2B544',
      red: '#FF5A5F',
      blue: '#4C9AFF',
      green: '#3DD68C',
      black: '#111214',
    });
    expect(Object.isFrozen(PALETTE)).toBe(true);
  });

  it('the highlighter is 45 % multiply', () => {
    expect(HIGHLIGHTER).toEqual({ alpha: 0.45, blend: 'multiply' });
  });

  it('heads and highlighters grow with the points and flatten above 7', () => {
    const points = [1, 2, 4, 7, 8, 30, 60];
    const heads = [10, 14, 22, 34, 35, 57, 87];
    const markers = [4, 8, 16, 28, 30, 74, 134];
    expect(points.map((pt) => arrowHeadPx(pt, 1))).toEqual(heads);
    expect(points.map((pt) => highlighterPx(pt, 1))).toEqual(markers);
    expect(points.map((pt) => arrowHeadPx(pt, 2))).toEqual(heads.map((px) => px * 2));
    expect(points.map((pt) => highlighterPx(pt, 2))).toEqual(markers.map((px) => px * 2));
  });

  it('scales design sizes by the monitor scale', () => {
    expect(stepRadius(2)).toBe(28);
    expect(stepRadius(1.5)).toBe(21);
    expect(textFontPx(18, 2)).toBe(36);
    expect(textFontPx(18, 1.5)).toBe(27);
    expect(mosaicBlock(6, 2)).toBe(36);
    expect(mosaicBlock(1, 1)).toBe(10);
    expect(mosaicBlock(99, 1)).toBe(30);
    expect(mosaicBlock(-3, 1)).toBe(10);
  });

  it.each([
    [1, [10, 12, 13, 15, 16, 18, 21, 24, 27, 30]],
    [1.25, [13, 15, 16, 19, 20, 23, 26, 30, 34, 38]],
    [1.5, [15, 18, 20, 23, 24, 27, 32, 36, 41, 45]],
    [2, [20, 24, 26, 30, 32, 36, 42, 48, 54, 60]],
  ])('has the decided mosaic cells at scale %f', (scale, cells) => {
    expect(cells.map((_, i) => mosaicBlock(i + 1, scale))).toEqual(cells);
  });

  it('accepts only #RRGGBB colours', () => {
    expect(isHexColor('#a1B2c3')).toBe(true);
    expect(['#abc', 'a1b2c3', '#a1b2c3ff', '#g1b2c3', ''].map(isHexColor)).toEqual([
      false,
      false,
      false,
      false,
      false,
    ]);
  });
});

describe('node specs', () => {
  it('highlighter renders at alpha 0.45 with multiply blend', () => {
    const spec = nodeSpec(
      { kind: 'highlighter', points: [0, 0, 10, 0], color: '#F2B544', strokeWidth: 16 },
      undefined,
      2,
    );
    expect(spec).toMatchObject({
      type: 'line',
      config: { opacity: 0.45, globalCompositeOperation: 'multiply', stroke: '#F2B544' },
    });
  });

  it('maps every shape kind to image-px Konva config', () => {
    const box = { x: 10, y: 20, width: 30, height: 40 };
    expect(nodeSpec({ kind: 'rect', box, color: '#FF5A5F', strokeWidth: 4 }, undefined, 1)).toEqual(
      {
        type: 'rect',
        config: { listening: false, ...box, stroke: '#FF5A5F', strokeWidth: 4 },
      },
    );
    expect(
      nodeSpec({ kind: 'ellipse', box, color: '#FF5A5F', strokeWidth: 2 }, undefined, 1),
    ).toMatchObject({ type: 'ellipse', config: { x: 25, y: 40, radiusX: 15, radiusY: 20 } });
    const a = { x: 1, y: 2 };
    const b = { x: 3, y: 4 };
    expect(
      nodeSpec({ kind: 'line', a, b, color: '#111214', strokeWidth: 7 }, undefined, 1),
    ).toMatchObject({ type: 'line', config: { points: [1, 2, 3, 4], strokeWidth: 7 } });
    expect(
      nodeSpec(
        { kind: 'arrow', a, b, color: '#111214', strokeWidth: 2, headSize: 14 },
        undefined,
        1,
      ),
    ).toMatchObject({
      type: 'arrow',
      config: { fill: '#111214', pointerLength: 14, pointerWidth: 14 },
    });
    const pen = nodeSpec(
      { kind: 'pen', points: [0, 0, 5, 5], color: '#3DD68C', strokeWidth: 4 },
      undefined,
      1,
    );
    expect(pen).toMatchObject({ type: 'line', config: { tension: 0.5 } });
    expect('opacity' in (pen.type === 'line' ? pen.config : {})).toBe(false);
    expect(nodeSpec({ kind: 'mosaic', box, block: 12 }, undefined, 2)).toMatchObject({
      type: 'rect',
      config: { ...box, strokeWidth: 2, dash: [8, 8] },
    });
    expect(
      nodeSpec({ kind: 'text', at: a, text: 'İ', color: '#4C9AFF', fontPx: 36 }, undefined, 2),
    ).toMatchObject({
      type: 'text',
      config: { x: 1, y: 2, text: 'İ', fontSize: 36, fill: '#4C9AFF' },
    });
  });

  it('a step badge shows its derived number in white', () => {
    const spec = nodeSpec(
      { kind: 'step', center: { x: 50, y: 60 }, color: '#FF5A5F', radius: 28 },
      3,
      2,
    );
    expect(spec).toMatchObject({
      type: 'step',
      group: { x: 50, y: 60 },
      circle: { radius: 28, fill: '#FF5A5F' },
      label: { text: '3', fill: '#FFFFFF', width: 56, fontSize: 28, fontStyle: 'bold' },
    });
  });
});

describe('geometry', () => {
  it('normalizes boxes from any corner', () => {
    expect(normalizeBox({ x: 10, y: 8 }, { x: 2, y: 3 })).toEqual({
      x: 2,
      y: 3,
      width: 8,
      height: 5,
    });
  });

  it('squares toward the drag direction', () => {
    expect(squareBox({ x: 0, y: 0 }, { x: 10, y: 4 })).toEqual({
      x: 0,
      y: 0,
      width: 10,
      height: 10,
    });
    expect(squareBox({ x: 10, y: 10 }, { x: 7, y: 2 })).toEqual({
      x: 2,
      y: 2,
      width: 8,
      height: 8,
    });
  });

  it('snaps angles to multiples of the step and keeps the length', () => {
    const b = snapAngle({ x: 0, y: 0 }, { x: 100, y: 3 }, Math.PI / 12);
    expect(b.x).toBeCloseTo(Math.hypot(100, 3));
    expect(b.y).toBeCloseTo(0);
  });

  it('clamps points and intersects boxes', () => {
    const bounds = { x: 0, y: 0, width: 10, height: 10 };
    expect(clampPt({ x: -5, y: 20 }, bounds)).toEqual({ x: 0, y: 10 });
    expect(intersect(bounds, { x: 5, y: 5, width: 10, height: 10 })).toEqual({
      x: 5,
      y: 5,
      width: 5,
      height: 5,
    });
    expect(intersect(bounds, { x: 10, y: 0, width: 5, height: 5 })).toBeNull();
  });
});

describe('tools', () => {
  it('rect-shift-square', () => {
    const draft = committed(drag('rect', { x: 0, y: 0 }, { x: 10, y: 4 }, shift));
    expect(draft).toEqual({
      kind: 'rect',
      box: { x: 0, y: 0, width: 10, height: 10 },
      color: '#4C9AFF',
      strokeWidth: 8,
    });
  });

  it('ellipse with shift is a circle', () => {
    const draft = committed(drag('ellipse', { x: 0, y: 0 }, { x: 10, y: 4 }, shift));
    expect(draft).toMatchObject({ kind: 'ellipse', box: { width: 10, height: 10 } });
    const free = committed(drag('ellipse', { x: 0, y: 0 }, { x: 10, y: 4 }));
    expect(free).toMatchObject({ box: { width: 10, height: 4 } });
  });

  it('line-shift-15deg', () => {
    const to = { x: 100 * Math.cos((22 * Math.PI) / 180), y: 100 * Math.sin((22 * Math.PI) / 180) };
    const draft = committed(drag('line', { x: 0, y: 0 }, to, shift));
    if (draft.kind !== 'line') throw new Error(draft.kind);
    const angle = Math.atan2(draft.b.y - draft.a.y, draft.b.x - draft.a.x);
    const step = Math.PI / 12;
    expect(Math.abs(angle - Math.round(angle / step) * step)).toBeLessThan(0.01);
    expect(Math.abs(angle - (22 * Math.PI) / 180)).toBeGreaterThan(0.01);
  });

  it('arrow carries a head size from its points', () => {
    const draft = committed(drag('arrow', { x: 0, y: 0 }, { x: 50, y: 0 }));
    expect(draft).toEqual({
      kind: 'arrow',
      a: { x: 0, y: 0 },
      b: { x: 50, y: 0 },
      color: '#4C9AFF',
      strokeWidth: 8,
      headSize: 44,
    });
  });

  it.each(['straight', 'curved', 'double'] as const)(
    'a %s arrow carries its style and the default bend',
    (arrowStyle) => {
      const context = { ...ctx, style: { ...ctx.style, arrowStyle } };
      const drawn = committed(drag('arrow', { x: 0, y: 0 }, { x: 50, y: 0 }, noMods, context));
      expect(drawn).toMatchObject({ kind: 'arrow', style: arrowStyle, bend: 0.2 });
    },
  );

  it('draws no curved arrow shorter than 2 px', () => {
    const context = { ...ctx, style: { ...ctx.style, arrowStyle: 'curved' as const } };
    const curvedTo = (x: number) =>
      drag('arrow', { x: 5, y: 5 }, { x, y: 5 }, noMods, context).kind;
    expect([5, 6.9, 7].map(curvedTo)).toEqual(['none', 'none', 'commit']);
  });

  const strokeTools = ['rect', 'ellipse', 'line', 'arrow', 'pen', 'highlighter'] as const;

  function drawn(id: ToolId, stroke: number, scale: number): StrokedShape {
    const context = { ...ctx, scale, style: { ...ctx.style, stroke } };
    const made = committed(drag(id, { x: 100, y: 100 }, { x: 400, y: 300 }, noMods, context));
    if (!('strokeWidth' in made)) throw new Error(made.kind);
    return { ...made, id: 1 };
  }

  it.each([
    ['rect', 10, 20],
    ['ellipse', 10, 20],
    ['line', 10, 20],
    ['arrow', 10, 20],
    ['pen', 10, 20],
    ['highlighter', 34, 68],
  ] as const)('%s draws 10 pt as %i px at 1x and %i px at 2x', (id, single, double) => {
    expect([1, 2].map((scale) => drawn(id, 10, scale).strokeWidth)).toEqual([single, double]);
  });

  it('every drawn stroke gives its points back', () => {
    const wrong: string[] = [];
    for (const id of strokeTools) {
      for (const scale of [1, 1.25, 1.5, 2]) {
        for (let pt = 1; pt <= 60; pt += 1) {
          const read = strokePtOf(drawn(id, pt, scale), scale);
          if (read !== pt) wrong.push(`${id} ${pt} at ${scale}: ${read}`);
        }
      }
    }
    expect(wrong).toEqual([]);
  });

  it('a width from elsewhere reads as the nearest points in the range', () => {
    const line = (strokeWidth: number) => ({ ...drawn('line', 4, 1), strokeWidth });
    expect([0.2, 3.4, 500].map((px) => strokePtOf(line(px), 1))).toEqual([1, 3, 60]);
  });

  it('shapes without a stroke have no points', () => {
    const box = boxOf(0, 0, 20, 20);
    const others = [
      shape.text({ x: 0, y: 0 }, 'a'),
      shape.step({ x: 5, y: 5 }),
      shape.mosaic(box),
      shape.image(box),
    ];
    expect(others.map((other) => strokePtOf(shapeOf(other), 2))).toEqual([null, null, null, null]);
  });

  it.each(strokeTools)('a restyled %s equals one drawn with the new points', (id) => {
    const before = { ...drawn(id, 4, 2), color: '#123456', id: 9 };
    const after = withStroke(before, 30, 2);
    expect(after).toEqual({ ...drawn(id, 30, 2), color: '#123456', id: 9 });
    expect(before.strokeWidth).not.toBe(after.strokeWidth);
  });

  it('a thick line is hit on its painted edge and missed beside it', () => {
    const tool = createTool('line');
    const context = { ...ctx, style: { ...ctx.style, stroke: 60 } };
    tool.down({ x: 100, y: 400 }, noMods, context);
    const line = docOf(committed(tool.up({ x: 700, y: 400 }, noMods, context)));
    const hit = (y: number) => hitShape(line, { x: 400, y }, ctx.tolerance, measure)?.kind ?? null;
    expect([458, 470].map(hit)).toEqual(['line', null]);
  });

  it('previews while dragging and drops clicks without extent', () => {
    const tool = createTool('rect');
    expect(tool.down({ x: 1, y: 1 }, noMods, ctx)).toEqual({ kind: 'none' });
    expect(tool.move({ x: 5, y: 6 }, noMods, ctx).kind).toBe('preview');
    expect(drag('rect', { x: 1, y: 1 }, { x: 1, y: 1 })).toEqual({ kind: 'none' });
    expect(drag('line', { x: 1, y: 1 }, { x: 1, y: 1 })).toEqual({ kind: 'none' });
    expect(createTool('rect').move({ x: 1, y: 1 }, noMods, ctx)).toEqual({ kind: 'none' });
    expect(createTool('pen').up({ x: 1, y: 1 }, noMods, ctx)).toEqual({ kind: 'none' });
  });

  it('cancel ends a drag', () => {
    const tool = createTool('ellipse');
    tool.down({ x: 1, y: 1 }, noMods, ctx);
    tool.cancel();
    expect(tool.up({ x: 9, y: 9 }, noMods, ctx)).toEqual({ kind: 'none' });
  });

  it('clamps points to the frame bounds', () => {
    const draft = committed(drag('line', { x: -20, y: 5 }, { x: 2000, y: 900 }));
    expect(draft).toMatchObject({ a: { x: 0, y: 5 }, b: { x: 1000, y: 800 } });
  });

  it('pen records a smoothed stroke that keeps its endpoints', () => {
    const tool = createTool('pen');
    tool.down({ x: 0, y: 0 }, noMods, ctx);
    for (let i = 1; i < 100; i += 1) tool.move({ x: i * 0.2, y: 0 }, noMods, ctx);
    const draft = committed(tool.up({ x: 20, y: 0 }, noMods, ctx));
    if (draft.kind !== 'pen') throw new Error(draft.kind);
    expect(draft.points.length).toBeLessThan(200);
    expect(draft.points.slice(0, 2)).toEqual([0, 0]);
    expect(draft.points.slice(-2)).toEqual([20, 0]);
    expect(draft.strokeWidth).toBe(8);
  });

  it.each([
    [1, 8],
    [2, 15],
  ])('a 60 pt pen at scale %i keeps a corner of %i px', (scale, side) => {
    const context = { ...ctx, scale, style: { ...ctx.style, stroke: 60 } };
    const corner = [100, 100, 100 + side, 100, 100 + side, 100 + side, 300, 300];
    const tool = createTool('pen');
    tool.down({ x: 100, y: 100 }, noMods, context);
    tool.move({ x: 100 + side, y: 100 }, noMods, context);
    tool.move({ x: 100 + side, y: 100 + side }, noMods, context);
    expect(committed(tool.up({ x: 300, y: 300 }, noMods, context))).toMatchObject({
      points: corner,
    });
  });

  it.each([
    ['pen', 7, 1.75],
    ['highlighter', 7, 7],
  ] as const)('a %s of %i pt at 1x still drops points closer than %f px', (id, stroke, gap) => {
    const context = { ...ctx, scale: 1, style: { ...ctx.style, stroke } };
    const tool = createTool(id);
    tool.down({ x: 0, y: 0 }, noMods, context);
    tool.move({ x: gap - 0.25, y: 0 }, noMods, context);
    tool.move({ x: gap, y: 0 }, noMods, context);
    expect(committed(tool.up({ x: 90, y: 0 }, noMods, context))).toMatchObject({
      points: [0, 0, gap, 0, 90, 0],
    });
  });

  it('a pen click leaves a dot', () => {
    const tool = createTool('pen');
    tool.down({ x: 3, y: 4 }, noMods, ctx);
    const draft = committed(tool.up({ x: 3, y: 4 }, noMods, ctx));
    expect(draft).toMatchObject({ points: [3, 4, 3, 4] });
  });

  it('pen stops recording at MAX_STROKE_POINTS', () => {
    const tool = createTool('pen');
    tool.down({ x: 0, y: 0 }, noMods, ctx);
    let last: ToolOutcome = { kind: 'none' };
    for (let i = 1; i < 20_100; i += 1) last = tool.move({ x: i % 2 ? 0 : 50, y: 0 }, noMods, ctx);
    if (last.kind !== 'preview' || last.draft.kind !== 'pen') throw new Error(last.kind);
    expect(last.draft.points.length).toBe(40_000);
  });

  it('highlighter is wide, uses the colour and keeps the alpha out of the colour', () => {
    const draft = committed(drag('highlighter', { x: 0, y: 0 }, { x: 30, y: 0 }));
    expect(draft).toMatchObject({
      kind: 'highlighter',
      color: '#4C9AFF',
      strokeWidth: 32,
    });
  });

  it('mosaic stores an integer box and the intensity block', () => {
    const draft = committed(drag('mosaic', { x: 10.4, y: 20.6 }, { x: 50.5, y: 61.2 }));
    expect(draft).toEqual({
      kind: 'mosaic',
      box: { x: 10, y: 21, width: 41, height: 40 },
      block: mosaicBlock(6, 2),
    });
  });

  it.each([
    ['pixelate', {}],
    ['blur', {}],
    ['solid', { color: '#4C9AFF' }],
  ] as const)(
    'a %s mosaic carries its mode, and the drawing colour only if it shows',
    (mode, ink) => {
      const tool = createTool('mosaic');
      const context = { ...ctx, style: { ...ctx.style, mosaicMode: mode } };
      tool.down({ x: 10, y: 20 }, noMods, context);
      expect(committed(tool.up({ x: 51, y: 60 }, noMods, context))).toEqual({
        kind: 'mosaic',
        box: { x: 10, y: 20, width: 41, height: 40 },
        block: 36,
        mode,
        ...ink,
      });
    },
  );

  it('text asks for an editor at the click point', () => {
    const tool = createTool('text');
    expect(tool.down({ x: 7, y: 9 }, noMods, ctx)).toEqual({
      kind: 'edit-text',
      at: { x: 7, y: 9 },
    });
    expect(tool.move({ x: 8, y: 9 }, noMods, ctx)).toEqual({ kind: 'none' });
    expect(tool.up({ x: 8, y: 9 }, noMods, ctx)).toEqual({ kind: 'none' });
  });

  it('step commits a badge on press', () => {
    const tool = createTool('step');
    expect(tool.down({ x: 7, y: 9 }, noMods, ctx)).toEqual({
      kind: 'commit',
      draft: { kind: 'step', center: { x: 7, y: 9 }, color: '#4C9AFF', radius: 28 },
    });
    expect(tool.up({ x: 7, y: 9 }, noMods, ctx)).toEqual({ kind: 'none' });
  });

  it('every tool id builds a controller with that id', () => {
    const ids: ToolId[] = [
      'rect',
      'ellipse',
      'line',
      'arrow',
      'pen',
      'highlighter',
      'mosaic',
      'text',
      'step',
      'select',
      'image',
      'crop',
    ];
    expect(ids.map((id) => createTool(id).id)).toEqual(ids);
  });

  it('image and crop do nothing on a drag', () => {
    for (const id of ['image', 'crop'] as const) {
      const tool = createTool(id);
      expect(tool.down({ x: 1, y: 1 }, noMods, ctx)).toEqual({ kind: 'none' });
      expect(tool.move({ x: 50, y: 40 }, noMods, ctx)).toEqual({ kind: 'none' });
      expect(tool.up({ x: 50, y: 40 }, noMods, ctx)).toEqual({ kind: 'none' });
    }
  });
});
