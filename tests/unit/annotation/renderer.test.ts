import Konva from 'konva';
import { afterAll, beforeAll, describe, expect, it, vi } from 'vitest';
import { addShape, emptyDoc, exportSelection, KonvaRenderer } from '../../../src/annotation';
import type { AnnotationDoc, FramePixels, ShapeDraft } from '../../../src/annotation';

const drawImage = vi.fn();

function stubContext(canvas: HTMLCanvasElement): CanvasRenderingContext2D {
  const state: Record<PropertyKey, unknown> = {
    canvas,
    drawImage,
    getImageData: (_x: number, _y: number, w: number, h: number) => new ImageData(w, h),
    getTransform: () => ({ a: 1, b: 0, c: 0, d: 1, e: 0, f: 0 }),
    measureText: (text: string) => ({
      width: text.length * 8,
      actualBoundingBoxAscent: 8,
      actualBoundingBoxDescent: 2,
      fontBoundingBoxAscent: 8,
      fontBoundingBoxDescent: 2,
    }),
  };
  const noop = (): void => {};
  return new Proxy(state, {
    get: (target, key) => (key in target ? target[key] : noop),
    set: (target, key, value) => {
      target[key] = value;
      return true;
    },
  }) as unknown as CanvasRenderingContext2D;
}

function stubCanvas(): HTMLCanvasElement {
  const canvas = document.createElement('canvas');
  const ctx = stubContext(canvas);
  Object.defineProperty(canvas, 'getContext', { value: () => ctx });
  return canvas;
}

const originalCreate = Konva.Util.createCanvasElement;

beforeAll(() => {
  Konva.setCanvasBackend({ name: 'unit-stub', createCanvas: stubCanvas });
});

afterAll(() => {
  Konva.setCanvasBackend({ name: 'web', createCanvas: originalCreate });
});

function frame(width = 40, height = 30): FramePixels {
  const data = new Uint8ClampedArray(width * height * 4);
  for (let i = 0; i < data.length; i += 1) data[i] = (i * 7) % 256;
  return { data, width, height };
}

function stage(width = 40, height = 30): Konva.Stage {
  const container = document.createElement('div');
  document.body.appendChild(container);
  return new Konva.Stage({ container, width, height });
}

function setup(): { layer: Konva.Layer; renderer: KonvaRenderer } {
  const layer = new Konva.Layer();
  stage().add(layer);
  return { layer, renderer: new KonvaRenderer(layer, { scale: 2 }) };
}

const classes = (layer: Konva.Layer): string[] => layer.getChildren().map((n) => n.getClassName());

const rect: ShapeDraft = {
  kind: 'rect',
  box: { x: 1, y: 1, width: 5, height: 5 },
  color: '#FF5A5F',
  strokeWidth: 2,
};
const mosaic: ShapeDraft = { kind: 'mosaic', box: { x: 2, y: 2, width: 10, height: 8 }, block: 4 };
const step: ShapeDraft = { kind: 'step', center: { x: 9, y: 9 }, color: '#4C9AFF', radius: 6 };

describe('KonvaRenderer', () => {
  it('keeps the covered frame, annotations and preview in one layer in that order', () => {
    const { layer, renderer } = setup();
    renderer.setFrame(stubCanvas(), frame());
    const doc = addShape(addShape(addShape(emptyDoc, rect), mosaic), step);
    renderer.render(doc, { ...rect, box: { x: 0, y: 0, width: 3, height: 3 } });
    expect(classes(layer)).toEqual(['Image', 'Rect', 'Group', 'Rect']);
    expect((layer.getChildren()[0] as Konva.Image).listening()).toBe(false);
    expect((layer.getChildren()[0] as Konva.Image).perfectDrawEnabled()).toBe(false);
  });

  it('diffs by id: unchanged shapes keep their node, renumbered steps are rebuilt', () => {
    const { layer, renderer } = setup();
    const doc = addShape(addShape(addShape(emptyDoc, step), rect), step);
    renderer.render(doc, null);
    const [first, second, third] = layer.getChildren();
    const withoutFirst: AnnotationDoc = { ...doc, shapes: doc.shapes.slice(1) };
    renderer.render(withoutFirst, null);
    const after = layer.getChildren();
    expect(after).toHaveLength(2);
    expect(after[0]).toBe(second);
    expect(after[1]).not.toBe(third);
    expect(first?.getParent()).toBeFalsy();
    expect((after[1] as Konva.Group).findOne('Text')?.getAttr('text')).toBe('1');
  });

  it('draws at most once per animation frame however often it renders', async () => {
    const { layer, renderer } = setup();
    const draw = vi.spyOn(layer, 'drawScene');
    let doc = emptyDoc;
    for (let i = 0; i < 5; i += 1) {
      doc = addShape(doc, rect);
      renderer.render(doc, { ...rect, box: { x: i, y: 0, width: 4, height: 4 } });
    }
    expect(draw).not.toHaveBeenCalled();
    await new Promise((resolve) => requestAnimationFrame(resolve));
    await new Promise((resolve) => requestAnimationFrame(resolve));
    expect(draw).toHaveBeenCalledTimes(1);
  });

  it('updates the preview node in place while a drag of the same kind continues', () => {
    const { layer, renderer } = setup();
    const points = [0, 0, 1, 1];
    renderer.render(emptyDoc, { kind: 'pen', points, color: '#111214', strokeWidth: 2 });
    const node = layer.getChildren()[0] as Konva.Line;
    points.push(5, 5);
    renderer.render(emptyDoc, { kind: 'pen', points, color: '#111214', strokeWidth: 2 });
    expect(layer.getChildren()[0]).toBe(node);
    expect(node.points()).toEqual([0, 0, 1, 1, 5, 5]);
    renderer.render(emptyDoc, step);
    expect(layer.getChildren()[0]).not.toBe(node);
    expect(classes(layer)).toEqual(['Group']);
  });

  it('covers the frame once it is set and covers a new frame again', () => {
    const { layer, renderer } = setup();
    const doc = addShape(addShape(emptyDoc, mosaic), rect);
    const shown = () => (layer.getChildren()[0] as Konva.Image).image();
    renderer.render(doc, null);
    expect(classes(layer)).toEqual(['Rect']);
    const source = stubCanvas();
    renderer.setFrame(source, frame());
    renderer.render(doc, null);
    expect(classes(layer)).toEqual(['Image', 'Rect']);
    const covered = shown();
    expect(covered).not.toBe(source);
    renderer.setFrame(source, frame());
    renderer.render(doc, null);
    expect(classes(layer)).toEqual(['Image', 'Rect']);
    expect(shown()).not.toBe(source);
    expect(shown()).not.toBe(covered);
  });

  it('skips a mosaic outside the frame and clears everything on destroy', () => {
    const { layer, renderer } = setup();
    renderer.setFrame(stubCanvas(), frame());
    const outside: ShapeDraft = {
      ...mosaic,
      box: { x: 100, y: 100, width: 4, height: 4 },
    } as ShapeDraft;
    renderer.render(addShape(addShape(emptyDoc, outside), rect), rect);
    expect(classes(layer)).toEqual(['Image', 'Rect', 'Rect']);
    expect(layer.clipFunc()).toBeTypeOf('function');
    renderer.destroy();
    expect(layer.getChildren()).toHaveLength(0);
    expect(layer.clipFunc()).toBeUndefined();
  });

  it('rejects a bad scale or frame', () => {
    const layer = new Konva.Layer();
    expect(() => new KonvaRenderer(layer, { scale: Number.NaN })).toThrow(RangeError);
    const renderer = new KonvaRenderer(layer, { scale: 1 });
    expect(() =>
      renderer.setFrame(stubCanvas(), { data: new Uint8ClampedArray(3), width: 1, height: 1 }),
    ).toThrow(RangeError);
  });
});

describe('exportSelection pipeline', () => {
  const doc = addShape(addShape(addShape(emptyDoc, mosaic), rect), step);

  it('composes at selection size and destroys its stage', async () => {
    let made: Konva.Stage | null = null;
    const out = await exportSelection(
      {
        frame: frame(),
        selection: { x: 2, y: 3, width: 20, height: 10 },
        doc,
        scale: 2,
        retina2x: true,
      },
      (w, h) => {
        made = stage(w, h);
        return made;
      },
    );
    expect([out.width, out.height, out.data.length]).toEqual([20, 10, 800]);
    expect(out.data).toBeInstanceOf(Uint8Array);
    expect(made).not.toBeNull();
    expect(Konva.stages).not.toContain(made);
  });

  it('downscales with high-quality smoothing when retina output is off', async () => {
    drawImage.mockClear();
    const out = await exportSelection(
      {
        frame: frame(),
        selection: { x: 0, y: 0, width: 40, height: 30 },
        doc,
        scale: 2,
        retina2x: false,
      },
      stage,
    );
    expect([out.width, out.height]).toEqual([20, 15]);
    expect(drawImage).toHaveBeenLastCalledWith(expect.anything(), 0, 0, 40, 30, 0, 0, 20, 15);
  });

  it('fails loudly without a 2d context', async () => {
    const dead = document.createElement('canvas');
    Object.defineProperty(dead, 'getContext', { value: () => null });
    vi.spyOn(Konva.Util, 'createCanvasElement').mockReturnValueOnce(dead);
    const factory = vi.fn(stage);
    await expect(
      exportSelection(
        {
          frame: frame(),
          selection: { x: 0, y: 0, width: 4, height: 4 },
          doc: emptyDoc,
          scale: 1,
          retina2x: true,
        },
        factory,
      ),
    ).rejects.toThrow('2d canvas context unavailable');
    expect(factory).not.toHaveBeenCalled();
  });
});
