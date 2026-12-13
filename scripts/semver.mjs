const pattern =
  /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-((?:0|[1-9]\d*|\d*[A-Za-z-][\dA-Za-z-]*)(?:\.(?:0|[1-9]\d*|\d*[A-Za-z-][\dA-Za-z-]*))*))?(?:\+[\dA-Za-z-]+(?:\.[\dA-Za-z-]+)*)?$/;

const isNumber = (part) => /^\d+$/.test(part);

function comparePart(a, b) {
  if (isNumber(a) && isNumber(b)) return Math.sign(Number(a) - Number(b));
  if (isNumber(a) !== isNumber(b)) return isNumber(a) ? -1 : 1;
  return a < b ? -1 : Number(a > b);
}

function parse(version) {
  const match = pattern.exec(version);
  return match && { numbers: match.slice(1, 4), pre: match[4]?.split('.') ?? [] };
}

export const isSemver = (version) => pattern.test(version);

export function compareSemver(left, right) {
  const a = parse(left);
  const b = parse(right);
  for (const [index, part] of a.numbers.entries()) {
    const order = comparePart(part, b.numbers[index]);
    if (order !== 0) return order;
  }
  if (a.pre.length === 0 || b.pre.length === 0) return Math.sign(b.pre.length - a.pre.length);
  for (const [index, part] of a.pre.entries()) {
    if (b.pre[index] === undefined) return 1;
    const order = comparePart(part, b.pre[index]);
    if (order !== 0) return order;
  }
  return Math.sign(a.pre.length - b.pre.length);
}
