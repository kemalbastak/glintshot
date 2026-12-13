import Konva from 'konva';

export function hide(node: Konva.Image, ctx: CanvasRenderingContext2D, root: HTMLElement): object {
  node.cache();
  const blur = Konva.Filters.Blur;
  node.filters([blur]);
  ctx.filter = 'blur(8px)';
  root.style.backdropFilter = 'blur(8px)';
  root.style.setProperty('backdrop-filter', 'blur(8px)');
  const style = { filter: 'blur(8px)' };
  const overlay = { 'backdrop-filter': 'blur(8px)' };
  return [style, overlay].filter((entry) => entry !== null);
}
