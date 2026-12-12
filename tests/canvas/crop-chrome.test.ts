import Konva from 'konva';
import { expect, it } from 'vitest';
import { ChromeRenderer } from '../../src/annotation';
import { pixel, stageFactory } from '../setup/canvas';

it('dims the image outside the crop and leaves the inside clear at any zoom', () => {
  const layer = new Konva.Layer({ listening: false });
  layer.getCanvas().setPixelRatio(1);
  stageFactory(400, 300).add(layer);
  const chrome = new ChromeRenderer(layer, { scale: 1 });
  const alphaAt = (x: number, y: number): number => {
    layer.draw();
    const ctx = layer.getCanvas()._canvas.getContext('2d');
    if (!ctx) throw new Error('2d canvas context unavailable');
    return pixel(ctx.getImageData(0, 0, 400, 300), x, y)[3] as number;
  };
  chrome.renderCrop(
    { x: 50, y: 40, width: 60, height: 50 },
    { x: 0, y: 0, width: 150, height: 120 },
  );
  expect([alphaAt(20, 20), alphaAt(130, 100)]).toEqual([140, 140]);
  expect([alphaAt(80, 65), alphaAt(200, 60)]).toEqual([0, 0]);
  chrome.setViewport({ zoom: 2, x: 10, y: 10 });
  expect([alphaAt(50, 50), alphaAt(270, 210)]).toEqual([140, 140]);
  expect([alphaAt(170, 140), alphaAt(350, 60)]).toEqual([0, 0]);
});
