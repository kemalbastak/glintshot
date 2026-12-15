import type { Box, Pt } from '../../../annotation';
import type { WindowRectView } from '../../../ipc/types';

function covers(box: Box, p: Pt): boolean {
  return p.x >= box.x && p.y >= box.y && p.x < box.x + box.width && p.y < box.y + box.height;
}

export function windowAt(windows: readonly WindowRectView[], p: Pt): WindowRectView | null {
  return windows.find((candidate) => covers(candidate, p)) ?? null;
}

export function nextWindow(
  windows: readonly WindowRectView[],
  current: WindowRectView | null,
  by: 1 | -1,
): WindowRectView | null {
  const from = current ? windows.indexOf(current) : by > 0 ? -1 : 0;
  return windows.at((from + by) % windows.length) ?? null;
}
