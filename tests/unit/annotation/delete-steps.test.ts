import { describe, expect, it } from 'vitest';
import type { AnnotationEngine } from '../../../src/annotation';
import { stepNumbers } from '../../../src/annotation/document';
import { click, engineWith } from '../../setup/engine';

const places = [
  { x: 60, y: 60 },
  { x: 160, y: 60 },
  { x: 260, y: 60 },
] as const;

function threeSteps(): AnnotationEngine {
  const engine = engineWith('step');
  for (const place of places) click(engine, place);
  engine.setTool('select');
  return engine;
}

function deleteStep(engine: AnnotationEngine, index: 0 | 1 | 2): void {
  engine.setTool('select');
  click(engine, places[index]);
  engine.deleteSelected();
}

const numbered = (engine: AnnotationEngine): [number, number][] => [...stepNumbers(engine.doc)];

describe('deleting steps', () => {
  it('closes the gap in the middle and keeps the ids in order', () => {
    const engine = threeSteps();
    deleteStep(engine, 1);
    expect(numbered(engine)).toEqual([
      [1, 1],
      [3, 2],
    ]);
  });

  it('closes the gap at the start', () => {
    const engine = threeSteps();
    deleteStep(engine, 0);
    expect(numbered(engine)).toEqual([
      [2, 1],
      [3, 2],
    ]);
  });

  it('numbers the next step by the count and gives it a fresh id', () => {
    const engine = threeSteps();
    deleteStep(engine, 1);
    engine.setTool('step');
    click(engine, { x: 200, y: 200 });
    expect(numbered(engine)).toEqual([
      [1, 1],
      [3, 2],
      [4, 3],
    ]);
  });

  it('undo restores the numbers and redo closes the gap again', () => {
    const engine = threeSteps();
    deleteStep(engine, 1);
    engine.undo();
    expect(numbered(engine)).toEqual([
      [1, 1],
      [2, 2],
      [3, 3],
    ]);
    engine.redo();
    expect(numbered(engine)).toEqual([
      [1, 1],
      [3, 2],
    ]);
  });
});
