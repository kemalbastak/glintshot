import { clampPt } from '../geometry';
import { MAX_STROKE_POINTS, simplifyRadial } from '../smoothing';
import type { Modifiers, Pt, ShapeDraft, ToolId, ToolStyle } from '../types';
import type { ToolContext, ToolController, ToolOutcome } from './tool';

const MAX_SMOOTHING_PT = 7;

export const NONE: ToolOutcome = Object.freeze({ kind: 'none' });

export interface Captured {
  style: ToolStyle;
  scale: number;
}

export abstract class DragTool implements ToolController {
  abstract readonly id: ToolId;
  private start: Pt | null = null;
  private captured: Captured | null = null;

  protected abstract draft(a: Pt, b: Pt, m: Modifiers, c: Captured): ShapeDraft | null;

  down(p: Pt, _m: Modifiers, ctx: ToolContext): ToolOutcome {
    this.start = clampPt(p, ctx.bounds);
    this.captured = { style: { ...ctx.style }, scale: ctx.scale };
    return NONE;
  }

  move(p: Pt, m: Modifiers, ctx: ToolContext): ToolOutcome {
    const draft = this.current(p, m, ctx);
    return draft ? { kind: 'preview', draft } : NONE;
  }

  up(p: Pt, m: Modifiers, ctx: ToolContext): ToolOutcome {
    const draft = this.current(p, m, ctx);
    this.cancel();
    return draft ? { kind: 'commit', draft } : NONE;
  }

  cancel(): void {
    this.start = null;
    this.captured = null;
  }

  private current(p: Pt, m: Modifiers, ctx: ToolContext): ShapeDraft | null {
    if (!this.start || !this.captured) return null;
    return this.draft(this.start, clampPt(p, ctx.bounds), m, this.captured);
  }
}

export abstract class FreehandTool implements ToolController {
  abstract readonly id: 'pen' | 'highlighter';
  private points: number[] | null = null;
  private captured: Captured | null = null;

  protected abstract width(c: Captured): number;

  down(p: Pt, _m: Modifiers, ctx: ToolContext): ToolOutcome {
    const q = clampPt(p, ctx.bounds);
    this.points = [q.x, q.y];
    this.captured = { style: { ...ctx.style }, scale: ctx.scale };
    return NONE;
  }

  move(p: Pt, _m: Modifiers, ctx: ToolContext): ToolOutcome {
    if (!this.points || !this.captured) return NONE;
    this.append(this.points, p, ctx);
    return { kind: 'preview', draft: this.draft(this.points, this.captured) };
  }

  up(p: Pt, _m: Modifiers, ctx: ToolContext): ToolOutcome {
    if (!this.points || !this.captured) return NONE;
    const q = clampPt(p, ctx.bounds);
    const n = this.points.length;
    if (n === 2 || this.points[n - 2] !== q.x || this.points[n - 1] !== q.y) {
      this.append(this.points, q, ctx);
    }
    const captured = this.captured;
    const smoothing = Math.min(this.width(captured) / 4, MAX_SMOOTHING_PT * captured.scale);
    const points = simplifyRadial(this.points, Math.max(1, smoothing));
    this.cancel();
    return { kind: 'commit', draft: this.draft(points, captured) };
  }

  private append(points: number[], p: Pt, ctx: ToolContext): void {
    if (points.length >= MAX_STROKE_POINTS * 2) return;
    const q = clampPt(p, ctx.bounds);
    points.push(q.x, q.y);
  }

  private draft(points: readonly number[], c: Captured): ShapeDraft {
    return { kind: this.id, points, color: c.style.color, strokeWidth: this.width(c) };
  }

  cancel(): void {
    this.points = null;
    this.captured = null;
  }
}
