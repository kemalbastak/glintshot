import { describe, expect, it, vi } from 'vitest';
import type { AnnotationDoc } from '../../../src/annotation/document';
import { sameContent } from '../../../src/annotation/fingerprint';
import type { Shape, ShapeDraft } from '../../../src/annotation/types';
import { drawn, engineWith } from '../../setup/engine';
import { boxOf, docOf, draft } from '../../setup/shapes';

const box = boxOf(10, 20, 50, 30);
const everyDraft: ShapeDraft[] = [
  draft.rect(box),
  draft.ellipse(box),
  draft.mosaic(box),
  draft.mosaic(box, 'solid'),
  draft.image(box),
  draft.line({ x: 1, y: 2 }, { x: 3, y: 4 }),
  draft.arrow({ x: 1, y: 2 }, { x: 3, y: 4 }),
  draft.pen(1, 2, 3, 4),
  draft.highlighter(1, 2, 3, 4),
  draft.text({ x: 1, y: 2 }, 'a'),
  draft.step({ x: 1, y: 2 }),
];

const withRegion = (doc: AnnotationDoc, region: AnnotationDoc['region']): AnnotationDoc => ({
  ...doc,
  region,
});

function changedLeaves(value: unknown): unknown[] {
  if (typeof value === 'number') return [value + 1];
  if (typeof value === 'string') return [`${value}x`];
  if (Array.isArray(value)) {
    return value.flatMap((item, i) =>
      changedLeaves(item).map((changed) => value.map((v, j) => (i === j ? changed : v))),
    );
  }
  return Object.entries(value as object).flatMap(([key, item]) =>
    changedLeaves(item).map((changed) => ({ ...(value as object), [key]: changed })),
  );
}

describe('sameContent', () => {
  it('is true for the same document and for equal copies', () => {
    const doc = docOf(...everyDraft);
    expect(sameContent(doc, doc)).toBe(true);
    expect(sameContent(doc, structuredClone(doc))).toBe(true);
    expect(sameContent(docOf(), docOf())).toBe(true);
  });

  it('ignores ids, the next id and the order of properties', () => {
    const doc = docOf(draft.rect(box), draft.step({ x: 1, y: 2 }));
    const other: AnnotationDoc = {
      ...doc,
      nextId: 90,
      shapes: doc.shapes.map(
        (s, i) => Object.fromEntries(Object.entries({ ...s, id: 50 + i }).reverse()) as Shape,
      ),
    };
    expect(sameContent(doc, other)).toBe(true);
  });

  it('sees a change of any property of any kind of shape', () => {
    for (const shape of everyDraft) {
      const variants = changedLeaves(shape) as ShapeDraft[];
      expect(variants.length).toBeGreaterThan(3);
      for (const variant of variants) {
        expect(sameContent(docOf(shape), docOf(variant)), JSON.stringify(variant)).toBe(false);
      }
    }
  });

  it('sees a missing, an added and a reordered shape', () => {
    const [a, b] = [draft.rect(box), draft.ellipse(box)];
    expect(sameContent(docOf(a, b), docOf(a))).toBe(false);
    expect(sameContent(docOf(a), docOf(a, b))).toBe(false);
    expect(sameContent(docOf(a, b), docOf(b, a))).toBe(false);
  });

  it('compares the region by all four numbers', () => {
    const doc = docOf(draft.rect(box));
    const region = boxOf(5, 6, 70, 80);
    expect(sameContent(withRegion(doc, region), withRegion(doc, { ...region }))).toBe(true);
    expect(sameContent(doc, withRegion(doc, region))).toBe(false);
    expect(sameContent(withRegion(doc, region), doc)).toBe(false);
    for (const key of ['x', 'y', 'width', 'height'] as const) {
      const changed = { ...region, [key]: region[key] + 1 };
      expect(sameContent(withRegion(doc, region), withRegion(doc, changed)), key).toBe(false);
    }
  });

  it('crop_without_shapes_is_dirty', () => {
    const engine = engineWith();
    const saved = engine.doc;
    engine.crop(boxOf(50, 40, 200, 100));
    expect(sameContent(engine.doc, saved)).toBe(false);
  });

  it('crop_right_edge_only_is_dirty', () => {
    const engine = engineWith();
    drawn(engine, 'rect', { x: 50, y: 50 }, { x: 100, y: 100 });
    const saved = engine.doc;
    engine.crop(boxOf(0, 0, 399, 300));
    expect(engine.doc.shapes).toEqual(saved.shapes);
    expect(sameContent(engine.doc, saved)).toBe(false);
  });

  it('undo_crop_is_clean', () => {
    const engine = engineWith();
    drawn(engine, 'rect', { x: 50.3, y: 50.7 }, { x: 100.1, y: 100.9 });
    const saved = structuredClone(engine.doc);
    engine.crop(boxOf(20, 30, 200, 100));
    engine.undo();
    expect(sameContent(engine.doc, saved)).toBe(true);
    engine.redo();
    expect(sameContent(engine.doc, saved)).toBe(false);
  });

  it('reads each shape once, however often it is compared', () => {
    const doc = docOf(draft.pen(1, 2, 3, 4), draft.rect(box));
    const copy = structuredClone(doc);
    const stringify = vi.spyOn(JSON, 'stringify');
    sameContent(doc, copy);
    expect(stringify).toHaveBeenCalledTimes(4);
    sameContent(doc, copy);
    sameContent(doc, { ...copy });
    expect(stringify).toHaveBeenCalledTimes(4);
    stringify.mockRestore();
  });
});
