export const MAX_STROKE_POINTS = 20_000;

export function simplifyRadial(flat: readonly number[], tolerance: number): number[] {
  if (flat.length % 2 !== 0) throw new RangeError(`odd point list length ${flat.length}`);
  if (!(tolerance >= 0)) throw new RangeError(`tolerance ${tolerance}`);
  const count = flat.length / 2;
  if (count <= 2) return [...flat];
  const out = [flat[0] as number, flat[1] as number];
  let lastX = out[0] as number;
  let lastY = out[1] as number;
  const sq = tolerance * tolerance;
  for (let i = 1; i < count - 1; i += 1) {
    const x = flat[2 * i] as number;
    const y = flat[2 * i + 1] as number;
    const dx = x - lastX;
    const dy = y - lastY;
    if (dx * dx + dy * dy >= sq) {
      out.push(x, y);
      lastX = x;
      lastY = y;
    }
  }
  out.push(flat[flat.length - 2] as number, flat[flat.length - 1] as number);
  return out;
}
