import type Konva from 'konva';
import { onTestFinished } from 'vitest';
import type { Box } from '../../src/annotation';

type Edges = [left: number, top: number, right: number, bottom: number];

export interface Comparison {
  at: string;
  sameFrame: string;
  hiddenPixels: string;
}

export function drawInSoftware(): void {
  const proto = HTMLCanvasElement.prototype;
  const original = Object.getOwnPropertyDescriptor(proto, 'getContext');
  if (!original) throw new Error('getContext is not on the canvas prototype');
  const getContext = original.value as (...args: unknown[]) => unknown;
  Object.defineProperty(proto, 'getContext', {
    ...original,
    value(this: HTMLCanvasElement, type: string, options?: object) {
      return Reflect.apply(getContext, this, [type, { ...options, willReadFrequently: true }]);
    },
  });
  onTestFinished(() => {
    Object.defineProperty(proto, 'getContext', original);
  });
}

export function differing(seen: readonly Comparison[]): Comparison[] {
  return seen.filter(({ sameFrame, hiddenPixels }) => sameFrame !== '' || hiddenPixels !== '');
}

export function reportScreens(title: string, seen: readonly Comparison[]): Comparison[] {
  const control = seen.filter(({ sameFrame }) => sameFrame !== '');
  const hidden = seen.filter(({ hiddenPixels }) => hiddenPixels !== '');
  const lines = [
    `${title}: the same frame drawn twice differs in ${control.length} of ${seen.length} screens, frames with other hidden pixels in ${hidden.length}`,
    ...control.map(({ at, sameFrame }) => `  same frame, ${at}: ${sameFrame}`),
    ...hidden.map(({ at, hiddenPixels }) => `  hidden pixels, ${at}: ${hiddenPixels}`),
  ];
  console.info(lines.join('\n'));
  return control.length === 0 ? hidden : [];
}

function canvasSize(source: CanvasImageSource): { width: number; height: number } {
  if (source instanceof ImageBitmap || source instanceof HTMLCanvasElement) return source;
  throw new Error('a frame is drawn from a bitmap or a canvas');
}

export function pixelsOf(source: CanvasImageSource): ImageData {
  const { width, height } = canvasSize(source);
  const canvas = document.createElement('canvas');
  canvas.width = width;
  canvas.height = height;
  const ctx = canvas.getContext('2d', { willReadFrequently: true });
  if (!ctx) throw new Error('2d canvas context unavailable');
  ctx.imageSmoothingEnabled = false;
  ctx.drawImage(source, 0, 0);
  return ctx.getImageData(0, 0, width, height);
}

export function drawnSources(layer: Konva.Layer): ImageData[] {
  const proto = CanvasRenderingContext2D.prototype;
  const original = Object.getOwnPropertyDescriptor(proto, 'drawImage');
  if (!original) throw new Error('drawImage is not on the context prototype');
  const draw = original.value as (...args: unknown[]) => void;
  const sources = new Set<CanvasImageSource>();
  Object.defineProperty(proto, 'drawImage', {
    ...original,
    value(this: CanvasRenderingContext2D, source: CanvasImageSource, ...rest: number[]) {
      sources.add(source);
      Reflect.apply(draw, this, [source, ...rest]);
    },
  });
  try {
    layer.draw();
  } finally {
    Object.defineProperty(proto, 'drawImage', original);
  }
  return [...sources].map(pixelsOf);
}

function edgesOnScreen(layer: Konva.Layer, box: Box): Edges {
  const ratio = layer.getCanvas().getPixelRatio();
  const { x, y } = layer.position();
  const { x: scaleX, y: scaleY } = layer.scale();
  return [
    (x + box.x * scaleX) * ratio,
    (y + box.y * scaleY) * ratio,
    (x + (box.x + box.width) * scaleX) * ratio,
    (y + (box.y + box.height) * scaleY) * ratio,
  ];
}

function distanceToEdge([left, top, right, bottom]: Edges, x: number, y: number): number {
  const outside = Math.hypot(Math.max(left - x, 0, x - right), Math.max(top - y, 0, y - bottom));
  return outside > 0 ? outside : Math.min(x - left, right - x, y - top, bottom - y);
}

const shortly = (edges: Edges): string => edges.map((value) => +value.toFixed(3)).join(' ');

export function screenDifference(
  a: ImageData,
  b: ImageData,
  at: { layer: Konva.Layer; mosaic: Box; image: Box },
): string {
  if (a.width !== b.width || a.height !== b.height) {
    return `sizes ${a.width}x${a.height} and ${b.width}x${b.height}`;
  }
  const mosaic = edgesOnScreen(at.layer, at.mosaic);
  const image = edgesOnScreen(at.layer, at.image);
  const bounds: Edges = [Infinity, Infinity, -Infinity, -Infinity];
  const places = {
    'at the image edge': 0,
    'at the mosaic edge': 0,
    'in the mosaic': 0,
    outside: 0,
  };
  const samples: string[] = [];
  let count = 0;
  let worst = 0;
  for (let i = 0; i < a.data.length; i += 4) {
    const p = a.data.subarray(i, i + 4);
    const q = b.data.subarray(i, i + 4);
    const delta = Math.max(...p.map((value, n) => Math.abs(value - (q[n] as number))));
    if (delta === 0) continue;
    const x = (i / 4) % a.width;
    const y = Math.floor(i / 4 / a.width);
    const [centreX, centreY] = [x + 0.5, y + 0.5];
    const inside =
      centreX > mosaic[0] && centreY > mosaic[1] && centreX < mosaic[2] && centreY < mosaic[3];
    if (distanceToEdge(image, centreX, centreY) <= 2) places['at the image edge'] += 1;
    else if (distanceToEdge(mosaic, centreX, centreY) <= 2) places['at the mosaic edge'] += 1;
    else places[inside ? 'in the mosaic' : 'outside'] += 1;
    count += 1;
    worst = Math.max(worst, delta);
    bounds[0] = Math.min(bounds[0], x);
    bounds[1] = Math.min(bounds[1], y);
    bounds[2] = Math.max(bounds[2], x);
    bounds[3] = Math.max(bounds[3], y);
    if (samples.length < 4) samples.push(`${x},${y} [${p.join()}] [${q.join()}]`);
  }
  if (count === 0) return '';
  const where = Object.entries(places).map(([place, pixels]) => `${pixels} ${place}`);
  return [
    `${count} of ${a.width}x${a.height} pixels differ by at most ${worst}`,
    where.join(', '),
    `within ${shortly(bounds)}`,
    `mosaic ${shortly(mosaic)}`,
    `image ${shortly(image)}`,
    ...samples,
  ].join('; ');
}

export function sourceDifference(a: readonly ImageData[], b: readonly ImageData[]): string {
  if (a.length !== b.length) return `${a.length} and ${b.length} sources`;
  const found = a.flatMap((source, n) => {
    const other = b[n] as ImageData;
    if (source.width !== other.width || source.height !== other.height) return [`source ${n} size`];
    const differing = source.data.reduce(
      (sum, value, i) => sum + (value === other.data[i] ? 0 : 1),
      0,
    );
    return differing > 0 ? [`source ${n}: ${differing} values`] : [];
  });
  return found.join('; ');
}
