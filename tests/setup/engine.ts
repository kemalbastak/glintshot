import { vi } from 'vitest';
import { AnnotationEngine } from '../../src/annotation';
import type {
  AssetStore,
  Modifiers,
  MosaicMode,
  Pt,
  Shape,
  ShapeId,
  ToolId,
  ToolStyle,
} from '../../src/annotation';
import { measure, noMods } from './shapes';

export const bounds = { x: 0, y: 0, width: 400, height: 300 };
const style: ToolStyle = { color: '#FF5A5F', stroke: 'medium', fontSizePt: 10, mosaicIntensity: 2 };

export function engineWith(
  tool: ToolId | null = 'select',
  assets: AssetStore | undefined = undefined,
): AnnotationEngine {
  return new AnnotationEngine({
    scale: 2,
    bounds,
    style,
    tool,
    measure,
    ...(assets && { assets }),
  });
}

export function drag(engine: AnnotationEngine, from: Pt, to: Pt, mods: Modifiers = noMods): void {
  engine.pointerDown(from, noMods);
  engine.pointerMove({ x: (from.x + to.x) / 2, y: (from.y + to.y) / 2 }, mods);
  engine.pointerMove(to, mods);
  engine.pointerUp(to, mods);
}

export function click(engine: AnnotationEngine, at: Pt): void {
  engine.pointerDown(at, noMods);
  engine.pointerUp(at, noMods);
}

export function drawn(engine: AnnotationEngine, tool: ToolId, from: Pt, to: Pt): ShapeId {
  engine.setTool(tool);
  drag(engine, from, to);
  engine.setTool('select');
  return engine.doc.shapes.at(-1)?.id ?? -1;
}

export function written(engine: AnnotationEngine, at: Pt, text: string): ShapeId {
  engine.setTool('text');
  click(engine, at);
  engine.commitText(text);
  engine.setTool('select');
  return engine.doc.shapes.at(-1)?.id ?? -1;
}

export function shapeById(engine: AnnotationEngine, id: ShapeId): Shape | undefined {
  return engine.doc.shapes.find((s) => s.id === id);
}

export function takeMosaicTool(mode: MosaicMode, take: () => void): void {
  const setTool = vi.spyOn(AnnotationEngine.prototype, 'setTool');
  take();
  const engine = setTool.mock.contexts[0] as AnnotationEngine | undefined;
  setTool.mockRestore();
  if (!engine) throw new Error('no tool was taken');
  engine.setDefaults({ ...engine.snapshot.style, mosaicMode: mode });
}
