import { afterEach, describe, expect, it } from 'vitest';
import { missingAccessibleNames } from '../../setup/a11y';

function mount(html: string): HTMLElement {
  const root = document.createElement('div');
  root.innerHTML = html;
  document.body.append(root);
  return root;
}

afterEach(() => {
  document.body.replaceChildren();
});

describe('missingAccessibleNames', () => {
  it('accepts names from text, aria-label, aria-labelledby, labels and title', () => {
    const root = mount(`
      <button>Save</button>
      <button aria-label="Close"><svg aria-hidden="true"></svg></button>
      <span id="t">Tools</span><div role="toolbar" aria-labelledby="t"></div>
      <label>Copy <input type="checkbox"></label>
      <label for="fmt">Format</label><select id="fmt"><option>PNG</option></select>
      <div role="button" title="Pin" tabindex="0"></div>
      <input type="hidden">
    `);
    expect(missingAccessibleNames(root)).toEqual([]);
  });

  it('flags controls without a usable name', () => {
    const root = mount(`
      <button><svg></svg></button>
      <button aria-label="  "></button>
      <button><span aria-hidden="true">x</span></button>
      <div role="toolbar"></div>
      <div role="button" aria-labelledby="missing"></div>
      <input type="checkbox">
      <select><option>PNG</option></select>
      <a href="./x"></a>
    `);
    expect(missingAccessibleNames(root)).toHaveLength(8);
  });

  it('includes the root element itself', () => {
    const root = mount('<button></button>');
    const button = root.querySelector('button');
    expect(button && missingAccessibleNames(button)).toHaveLength(1);
  });
});
