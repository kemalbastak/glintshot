import type Konva from 'konva';

const ROUNDING_SLACK = 1e-4;

type LayerClip = NonNullable<Konva.LayerConfig['clipFunc']>;

export function wholePixelClip(width: number, height: number): LayerClip {
  return ({ _context: ctx }) => {
    const toScreen = ctx.getTransform();
    const { a: scaleX, d: scaleY, e: x, f: y } = toScreen;
    const left = Math.ceil(x - ROUNDING_SLACK);
    const top = Math.ceil(y - ROUNDING_SLACK);
    const right = Math.floor(x + width * scaleX + ROUNDING_SLACK);
    const bottom = Math.floor(y + height * scaleY + ROUNDING_SLACK);
    ctx.setTransform(1, 0, 0, 1, 0, 0);
    ctx.rect(left, top, Math.max(0, right - left), Math.max(0, bottom - top));
    ctx.setTransform(toScreen);
  };
}
