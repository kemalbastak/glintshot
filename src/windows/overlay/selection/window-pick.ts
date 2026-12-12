import type { Box, Pt } from '../../../annotation';
import type { WindowRectView } from '../../../ipc/types';

function covers(box: Box, p: Pt): boolean {
  return p.x >= box.x && p.y >= box.y && p.x < box.x + box.width && p.y < box.y + box.height;
}

export function windowAt(windows: readonly WindowRectView[], p: Pt): WindowRectView | null {
  return windows.find((candidate) => covers(candidate, p)) ?? null;
}
