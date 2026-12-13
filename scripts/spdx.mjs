export function parseSpdx(expression) {
  const tokens = expression.match(/[()/]|[^\s()/]+/g) ?? [];
  let at = 0;

  function operand() {
    const token = tokens[at++];
    if (token === '(') {
      const inner = either();
      if (tokens[at++] !== ')') throw new SyntaxError(expression);
      return inner;
    }
    if (token === undefined || /^(?:[)/]|AND|OR|WITH)$/.test(token)) {
      throw new SyntaxError(expression);
    }
    if (tokens[at] !== 'WITH') return { id: token };
    const exception = tokens[at + 1];
    if (exception === undefined) throw new SyntaxError(expression);
    at += 2;
    return { id: `${token} WITH ${exception}` };
  }

  function both() {
    const parts = [operand()];
    while (tokens[at] === 'AND') {
      at += 1;
      parts.push(operand());
    }
    return parts.length === 1 ? parts[0] : { all: parts };
  }

  function either() {
    const parts = [both()];
    while (tokens[at] === 'OR' || tokens[at] === '/') {
      at += 1;
      parts.push(both());
    }
    return parts.length === 1 ? parts[0] : { any: parts };
  }

  const parsed = either();
  if (at !== tokens.length) throw new SyntaxError(expression);
  return parsed;
}

export function isAllowed(node, allowed) {
  if (node.any) return node.any.some((part) => isAllowed(part, allowed));
  if (node.all) return node.all.every((part) => isAllowed(part, allowed));
  return allowed.has(node.id);
}

export function idsOf(node) {
  return node.id ? [node.id] : (node.any ?? node.all).flatMap(idsOf);
}
