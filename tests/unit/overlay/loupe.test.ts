import { mount } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Box, Pt } from '../../../src/annotation';
import { createAppI18n } from '../../../src/i18n';
import Loupe from '../../../src/windows/overlay/components/Loupe.vue';
import type { SelState } from '../../../src/windows/overlay/selection/selection-machine';

const monitor: Box = { x: 0, y: 0, width: 1728, height: 1117 };
const source = document.createElement('canvas');
const context = { clearRect: vi.fn(), drawImage: vi.fn(), imageSmoothingEnabled: true };

beforeEach(() => {
  vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue(context as never);
});

afterEach(() => {
  vi.restoreAllMocks();
  context.drawImage.mockClear();
});

function loupe(phase: SelState['phase'], point: Pt = { x: 1600, y: 1000 }) {
  return mount(Loupe, {
    props: { phase, point, scale: 2, monitor, source },
    global: { plugins: [createAppI18n('en')] },
  });
}

describe('loupe', () => {
  it('loupe-visibility-coords-edges', async () => {
    for (const phase of ['idle', 'selected', 'moving'] as const) {
      expect(loupe(phase).find('.loupe').exists(), phase).toBe(false);
    }
    for (const phase of ['creating', 'resizing'] as const) {
      expect(loupe(phase).find('.loupe').exists(), phase).toBe(true);
    }

    const wrapper = loupe('creating');
    const position = (): number[] => {
      const { left, top } = wrapper.get<HTMLElement>('.loupe').element.style;
      return [parseFloat(left), parseFloat(top)];
    };
    expect(wrapper.get('.loupe__coords').text()).toBe('1600, 1000');
    expect(position()).toEqual([820, 520]);
    const edges: Array<[string, Pt, number[]]> = [
      ['left and top', { x: 0, y: 0 }, [20, 20]],
      ['right', { x: 3456, y: 1000 }, [1588, 520]],
      ['bottom', { x: 1600, y: 2234 }, [820, 955]],
    ];
    for (const [edge, point, expected] of edges) {
      await wrapper.setProps({ point });
      expect(wrapper.get('.loupe__coords').text(), edge).toBe(`${point.x}, ${point.y}`);
      expect(position(), edge).toEqual(expected);
    }
  });

  it('magnifies only the 15 × 15 pixels around the cursor, unsmoothed', async () => {
    context.imageSmoothingEnabled = true;
    const wrapper = loupe('creating');
    await wrapper.vm.$nextTick();
    expect(context.imageSmoothingEnabled).toBe(false);
    await wrapper.setProps({ point: { x: 7, y: 300 } });
    expect(context.drawImage.mock.calls).toEqual([
      [source, 1593, 993, 15, 15, 0, 0, 120, 120],
      [source, 0, 293, 15, 15, 0, 0, 120, 120],
    ]);
  });
});
