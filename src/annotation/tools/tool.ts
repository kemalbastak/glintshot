import type { AnnotationDoc } from '../document';
import type { MeasureText } from '../hit-test';
import type { Box, Modifiers, Pt, Shape, ShapeDraft, ShapeId, ToolId, ToolStyle } from '../types';
import { ArrowTool } from './arrow';
import { EllipseTool } from './ellipse';
import { HighlighterTool } from './highlighter';
import { InertTool } from './inert';
import { LineTool } from './line';
import { MosaicTool } from './mosaic';
import { PenTool } from './pen';
import { RectTool } from './rect';
import { SelectTool } from './select';
import { StepTool } from './step';
import { TextTool } from './text';

export interface ToolContext {
  style: ToolStyle;
  scale: number;
  bounds: Box;
  frame: Box;
  doc: AnnotationDoc;
  selected: ShapeId | null;
  tolerance: number;
  measure: MeasureText;
}

export type ToolOutcome =
  | { kind: 'none' }
  | { kind: 'select'; id: ShapeId | null }
  | { kind: 'transform'; shape: Shape; done: boolean }
  | { kind: 'preview'; draft: ShapeDraft }
  | { kind: 'commit'; draft: ShapeDraft }
  | { kind: 'edit-text'; at: Pt };

export interface ToolController {
  readonly id: ToolId;
  down(p: Pt, m: Modifiers, ctx: ToolContext): ToolOutcome;
  move(p: Pt, m: Modifiers, ctx: ToolContext): ToolOutcome;
  up(p: Pt, m: Modifiers, ctx: ToolContext): ToolOutcome;
  cancel(): void;
}

const factories: Readonly<Record<ToolId, () => ToolController>> = {
  rect: () => new RectTool(),
  ellipse: () => new EllipseTool(),
  line: () => new LineTool(),
  arrow: () => new ArrowTool(),
  pen: () => new PenTool(),
  highlighter: () => new HighlighterTool(),
  mosaic: () => new MosaicTool(),
  text: () => new TextTool(),
  step: () => new StepTool(),
  select: () => new SelectTool(),
  image: () => new InertTool('image'),
  crop: () => new InertTool('crop'),
};

export function createTool(id: ToolId): ToolController {
  return factories[id]();
}
