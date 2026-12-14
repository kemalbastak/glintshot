import { mount, type VueWrapper } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import ModalDialog from '../../../src/components/ModalDialog.vue';
import { createAppI18n } from '../../../src/i18n';
import { missingAccessibleNames } from '../../setup/a11y';

let opener: HTMLButtonElement;
let wrapper: VueWrapper;

beforeEach(() => {
  opener = document.createElement('button');
  document.body.append(opener);
  opener.focus();
});

afterEach(() => {
  wrapper.unmount();
  opener.remove();
  vi.restoreAllMocks();
});

function open(props: Record<string, unknown> = {}): void {
  wrapper = mount(ModalDialog, {
    props: { title: 'Clear it?', body: 'All of it goes.', confirmLabel: 'Clear', ...props },
    slots: { default: '<input type="checkbox" aria-label="Keep some" />' },
    global: { plugins: [createAppI18n('en')] },
    attachTo: document.body,
  });
}

const focused = () => document.activeElement;
const buttons = () => wrapper.findAll<HTMLButtonElement>('button');
const texts = () => buttons().map((button) => button.text());

function idsText(attribute: string): string | null | undefined {
  const id = wrapper.get('dialog').attributes(attribute);
  return id === undefined ? undefined : document.getElementById(id)?.textContent;
}

function press(key: string, target: Element = wrapper.element as Element): KeyboardEvent {
  const event = new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true });
  target.dispatchEvent(event);
  return event;
}

describe('ModalDialog', () => {
  it('opens as a native modal that its title names and its text describes', () => {
    const showModal = vi.spyOn(HTMLDialogElement.prototype, 'showModal');
    open();
    expect(showModal).toHaveBeenCalledTimes(1);
    expect(wrapper.element.tagName).toBe('DIALOG');
    expect(idsText('aria-labelledby')).toBe('Clear it?');
    expect(idsText('aria-describedby')).toBe('All of it goes.');
    expect(wrapper.get('h2').text()).toBe('Clear it?');
    expect(texts()).toEqual(['Cancel', 'Clear']);
    expect(missingAccessibleNames(wrapper.element as Element)).toEqual([]);
  });

  it('needs neither a text nor a confirm button', () => {
    open({ body: undefined, confirmLabel: undefined });
    expect(idsText('aria-describedby')).toBeUndefined();
    expect(texts()).toEqual(['Cancel']);
  });

  it('focuses its first control, or Cancel if confirming destroys something', () => {
    open();
    expect(focused()).toBe(wrapper.get('input').element);
    wrapper.unmount();
    open({ danger: true });
    expect(focused()).toBe(buttons()[0]?.element);
  });

  it('gives the focus back to the control that opened it', () => {
    open();
    expect(focused()).not.toBe(opener);
    wrapper.unmount();
    expect(focused()).toBe(opener);
  });

  it('tells which button was pressed', async () => {
    open();
    await buttons()[1]?.trigger('click');
    expect(wrapper.emitted()).toMatchObject({ confirm: [[]] });
    expect(wrapper.emitted('cancel')).toBeUndefined();
    await buttons()[0]?.trigger('click');
    expect(wrapper.emitted('cancel')).toHaveLength(1);
  });

  it('cancels once with Escape and stays open until its owner closes it', () => {
    open();
    expect(press('Escape').defaultPrevented).toBe(true);
    expect(wrapper.emitted('cancel')).toHaveLength(1);
    const native = new Event('cancel', { cancelable: true });
    wrapper.element.dispatchEvent(native);
    expect(native.defaultPrevented).toBe(true);
    expect(wrapper.emitted('cancel')).toHaveLength(2);
    expect((wrapper.element as HTMLDialogElement).open).toBe(true);
  });

  it('switches its buttons and Escape off while it is busy and keeps the focus inside', async () => {
    open({ danger: true });
    buttons()[1]?.element.focus();
    await wrapper.setProps({ busy: true });
    expect(buttons().map((button) => button.element.disabled)).toEqual([true, true]);
    expect(focused()).toBe(wrapper.element);
    expect(press('Escape').defaultPrevented).toBe(true);
    const native = new Event('cancel', { cancelable: true });
    wrapper.element.dispatchEvent(native);
    expect(native.defaultPrevented).toBe(true);
    expect(wrapper.emitted('cancel')).toBeUndefined();
  });

  it('shows an error and returns to the confirm button after a failed try', async () => {
    open({ danger: true, busy: true });
    expect(wrapper.find('[role="alert"]').exists()).toBe(false);
    await wrapper.setProps({ busy: false, error: 'It did not work.' });
    expect(wrapper.get('[role="alert"]').text()).toBe('It did not work.');
    expect(focused()).toBe(buttons()[1]?.element);
  });
});
