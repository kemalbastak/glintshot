import { describe, expect, it } from 'vitest';
import type { Box, Modifiers, Pt } from '../../../src/annotation';
import {
  HANDLES,
  initialSel,
  selDown,
  selMove,
  selUp,
  type Hit,
  type SelState,
} from '../../../src/windows/overlay/selection/selection-machine';
import layouts from '../../../crates/glintshot-core/tests/fixtures/geometry/layouts.json';

const monitors = Object.values(layouts.layouts).flatMap((layout) => layout.monitors);

function random(seed: number): () => number {
  let state = seed >>> 0;
  return () => {
    state = (state + 0x6d2b79f5) >>> 0;
    let t = Math.imul(state ^ (state >>> 15), 1 | state);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

function violation(rect: Box | null, bounds: Box): string | null {
  if (!rect) return null;
  const inside =
    rect.x >= bounds.x &&
    rect.y >= bounds.y &&
    rect.x + rect.width <= bounds.x + bounds.width &&
    rect.y + rect.height <= bounds.y + bounds.height &&
    rect.width >= 0 &&
    rect.height >= 0;
  const whole = [rect.x, rect.y, rect.width, rect.height].every(Number.isInteger);
  return inside && whole ? null : JSON.stringify(rect);
}

describe('selection properties', () => {
  it('prop-selection-in-bounds', () => {
    expect(new Set(monitors.map((m) => m.scale))).toEqual(new Set([1, 1.5, 2]));
    expect(monitors.some((m) => m.logical.x < 0)).toBe(true);
    expect(monitors.some((m) => m.logical.y < 0)).toBe(true);
    const next = random(20261212);
    const failures: string[] = [];
    let finished = 0;
    for (const monitor of monitors) {
      const bounds = {
        x: Math.round(monitor.logical.x * monitor.scale),
        y: Math.round(monitor.logical.y * monitor.scale),
        ...monitor.physical,
      };
      const point = (): Pt => ({
        x: Math.round(bounds.x + (next() * 1.6 - 0.3) * bounds.width),
        y: Math.round(bounds.y + (next() * 1.6 - 0.3) * bounds.height),
      });
      const modifiers = (): Modifiers => ({
        shift: next() < 0.5,
        alt: false,
        meta: false,
        ctrl: false,
      });
      for (let run = 0; run < 150; run += 1) {
        let state: SelState = initialSel;
        for (let drag = 0; drag < 4; drag += 1) {
          const hits: Hit[] = [
            { kind: 'outside' },
            { kind: 'inside' },
            ...HANDLES.map((handle) => ({ kind: 'handle', handle }) as const),
          ];
          const hit = state.rect ? hits[Math.floor(next() * hits.length)] : hits[0];
          state = selDown(state, point(), hit as Hit);
          for (let move = 0; move < 3; move += 1) {
            state = selMove(state, point(), modifiers(), bounds);
            const bad = violation(state.rect, bounds);
            if (bad) failures.push(`monitor ${monitor.id} ${state.phase} ${bad}`);
          }
          const up = selUp(state, point(), modifiers(), bounds);
          const bad = violation(up.state.rect, bounds);
          if (bad) failures.push(`monitor ${monitor.id} released ${bad}`);
          if (!up.cancelled) finished += 1;
          state = up.state;
        }
      }
    }
    expect(failures.slice(0, 5)).toEqual([]);
    expect(finished).toBeGreaterThan(1000);
  });
});
