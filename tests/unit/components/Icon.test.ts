import { mount } from '@vue/test-utils';
import { describe, expect, it } from 'vitest';
import Icon from '../../../src/components/Icon.vue';
import { icons, type IconName } from '../../../src/components/icons';

const required: IconName[] = [
  'cancel',
  'rect',
  'ellipse',
  'line',
  'arrow',
  'pen',
  'highlighter',
  'mosaic',
  'text',
  'step',
  'undo',
  'redo',
  'save',
  'copy',
  'close',
  'check',
];

describe('icons.ts', () => {
  it('provides every icon the M1 chrome needs', () => {
    for (const name of required) expect(icons[name]?.length, name).toBeGreaterThan(0);
  });

  it('uses only svg shape elements on the 24 grid and no emoji', () => {
    for (const [name, shapes] of Object.entries(icons)) {
      for (const shape of shapes) {
        expect(['path', 'rect', 'circle', 'ellipse'], name).toContain(shape.tag);
        for (const [attr, value] of Object.entries(shape.attrs)) {
          expect(value, `${name}.${attr}`).not.toMatch(/\p{Extended_Pictographic}/u);
          if (['x', 'y', 'cx', 'cy', 'width', 'height', 'r', 'rx', 'ry'].includes(attr)) {
            const n = Number(value);
            expect(n >= 0 && n <= 24, `${name}.${attr}=${value}`).toBe(true);
          }
        }
        if (shape.tag === 'path') {
          const numbers = (shape.attrs.d ?? '').match(/-?\d*\.?\d+/g) ?? [];
          expect(numbers.length, name).toBeGreaterThan(0);
          for (const n of numbers) expect(Math.abs(Number(n)), `${name} d`).toBeLessThanOrEqual(24);
        }
      }
    }
  });
});

describe('Icon.vue', () => {
  it('renders a decorative 24-grid stroke svg', () => {
    const wrapper = mount(Icon, { props: { name: 'rect' } });
    const svg = wrapper.find('svg');
    expect(svg.attributes()).toMatchObject({
      viewBox: '0 0 24 24',
      'stroke-width': '1.8',
      fill: 'none',
      stroke: 'currentColor',
      'stroke-linecap': 'round',
      'stroke-linejoin': 'round',
      'aria-hidden': 'true',
      focusable: 'false',
      width: '20',
      height: '20',
    });
    const rect = svg.find('rect');
    expect(rect.attributes()).toMatchObject({
      x: '4',
      y: '5',
      width: '16',
      height: '14',
      rx: '1.5',
    });
  });

  it('renders every shape of the icon in the svg namespace', () => {
    const wrapper = mount(Icon, { props: { name: 'mosaic', size: 16 } });
    const children = wrapper.find('svg').element.children;
    expect(children).toHaveLength(icons.mosaic.length);
    for (const child of children) expect(child.namespaceURI).toBe('http://www.w3.org/2000/svg');
    expect(wrapper.find('svg').attributes('width')).toBe('16');
  });
});
