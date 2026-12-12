import { describe, expect, it } from 'vitest';
import type { Pt } from '../../../src/annotation';
import { CropRect } from '../../../src/windows/editor/crop-rect';
import { boxOf, noMods } from '../../setup/shapes';

const bounds = boxOf(0, 0, 400, 300);

function drag(crop: CropRect, from: Pt, to: Pt): void {
  crop.down(from, 1);
  crop.move(to, noMods);
  crop.up(to, noMods);
}

describe('crop rectangle', () => {
  it('starts as the whole image', () => {
    const crop = new CropRect(bounds);
    expect(crop.box).toEqual(bounds);
    expect(crop.tooSmall).toBe(false);
  });

  it('is drawn anew inside the whole image, moved by its inside and resized by its handles', () => {
    const crop = new CropRect(bounds);
    drag(crop, { x: 100, y: 80 }, { x: 250, y: 200 });
    expect(crop.box).toEqual(boxOf(100, 80, 150, 120));
    drag(crop, { x: 175, y: 140 }, { x: 195, y: 150 });
    expect(crop.box).toEqual(boxOf(120, 90, 150, 120));
    drag(crop, { x: 270, y: 210 }, { x: 300, y: 250 });
    expect(crop.box).toEqual(boxOf(120, 90, 180, 160));
    drag(crop, { x: 120, y: 170 }, { x: 60, y: 170 });
    expect(crop.box).toEqual(boxOf(60, 90, 240, 160));
  });

  it('takes the handles of the whole image at its edge', () => {
    const crop = new CropRect(bounds);
    drag(crop, { x: 398, y: 150 }, { x: 300, y: 150 });
    expect(crop.box).toEqual(boxOf(0, 0, 302, 300));
  });

  it('stays inside the image', () => {
    const crop = new CropRect(bounds);
    drag(crop, { x: 200, y: 150 }, { x: 900, y: 900 });
    expect(crop.box).toEqual(boxOf(200, 150, 200, 150));
  });

  it('keeps the last rectangle after a click without a drag and after a cancelled drag', () => {
    const crop = new CropRect(bounds);
    drag(crop, { x: 100, y: 80 }, { x: 250, y: 200 });
    drag(crop, { x: 350, y: 280 }, { x: 350, y: 280 });
    expect(crop.box).toEqual(boxOf(100, 80, 150, 120));
    crop.down({ x: 350, y: 280 }, 1);
    crop.move({ x: 300, y: 240 }, noMods);
    crop.cancel();
    expect(crop.box).toEqual(boxOf(100, 80, 150, 120));
  });

  it('knows when it is smaller than 8 x 8 px', () => {
    const crop = new CropRect(bounds);
    drag(crop, { x: 100, y: 80 }, { x: 107, y: 180 });
    expect(crop.tooSmall).toBe(true);
    const enough = new CropRect(bounds);
    drag(enough, { x: 100, y: 80 }, { x: 108, y: 88 });
    expect(enough.tooSmall).toBe(false);
  });

  it('reaches a handle from the same distance on the screen at every zoom', () => {
    const crop = new CropRect(bounds);
    drag(crop, { x: 100, y: 80 }, { x: 250, y: 200 });
    expect(crop.cursor({ x: 262, y: 212 }, 1)).toBe('nwse-resize');
    expect(crop.cursor({ x: 262, y: 212 }, 4)).toBe('crosshair');
    expect(crop.cursor({ x: 290, y: 240 }, 0.25)).toBe('nwse-resize');
    expect(crop.cursor({ x: 175, y: 140 }, 4)).toBe('move');
  });
});
