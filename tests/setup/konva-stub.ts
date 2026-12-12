import Konva from 'konva';

function stubContext(canvas: HTMLCanvasElement): CanvasRenderingContext2D {
  const state: Record<PropertyKey, unknown> = {
    canvas,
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

export function stubCanvas(): HTMLCanvasElement {
  const canvas = document.createElement('canvas');
  const context = stubContext(canvas);
  Object.defineProperty(canvas, 'getContext', { value: () => context });
  return canvas;
}

export function installKonvaStub(): () => void {
  const createCanvas = Konva.Util.createCanvasElement;
  Konva.setCanvasBackend({ name: 'unit-stub', createCanvas: stubCanvas });
  return () => Konva.setCanvasBackend({ name: 'web', createCanvas });
}
