import { describe, expect, it } from 'vitest';
import { toolItems } from '../../../src/annotation-ui/toolbar-items';

describe('toolbar items', () => {
  it('marks the active tool and keeps the order of the list', () => {
    expect(toolItems(['select', 'rect', 'step'], 'rect')).toEqual([
      { tool: 'select', pressed: false },
      { tool: 'rect', pressed: true },
      { tool: 'step', pressed: false },
    ]);
  });

  it('gives insert image no pressed state, because it opens a dialog', () => {
    for (const active of ['image', 'rect', null] as const) {
      expect(toolItems(['image'], active)).toEqual([{ tool: 'image', pressed: undefined }]);
    }
  });
});
