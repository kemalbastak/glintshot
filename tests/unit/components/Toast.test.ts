import { mount } from '@vue/test-utils';
import { describe, expect, it } from 'vitest';
import Toast from '../../../src/components/Toast.vue';
import { createAppI18n } from '../../../src/i18n';
import type { ToastView } from '../../../src/ipc/types';
import { missingAccessibleNames } from '../../setup/a11y';

const saveFailed: ToastView = {
  id: 7,
  key: 'toast.saveFailed',
  params: { folder: 'Screenshots' },
  action: { id: 'chooseFolder', labelKey: 'toast.action.chooseFolder' },
};

function mountToast(toast: ToastView, locale: 'en' | 'tr' = 'en') {
  return mount(Toast, { props: { toast }, global: { plugins: [createAppI18n(locale)] } });
}

describe('Toast', () => {
  it('renders the translated message with params as a status region', () => {
    const wrapper = mountToast(saveFailed);
    expect(wrapper.attributes('role')).toBe('status');
    expect(wrapper.text()).toContain("Couldn't save the image to Screenshots");
  });

  it.each<[ToastView['key'], boolean]>([
    ['toast.saveFailed', true],
    ['toast.captureFailed', true],
    ['toast.imageInvalid', true],
    ['toast.saveFolderFallback', false],
    ['toast.settingsReset', false],
  ])('marks %s as an error: %s', (key, isError) => {
    const wrapper = mountToast({ id: 1, key, params: { folder: 'Screenshots' }, action: null });
    expect(wrapper.find('[data-test="toast-warning"]').exists()).toBe(isError);
  });

  it('offers the action and emits it with the toast id', async () => {
    const wrapper = mountToast(saveFailed);
    const action = wrapper.get('[data-test="toast-action"]');
    expect(action.text()).toBe('Choose folder…');
    await action.trigger('click');
    expect(wrapper.emitted('action')).toEqual([[7, 'chooseFolder']]);
  });

  it('dismisses through a named icon button', async () => {
    const wrapper = mountToast({ ...saveFailed, action: null }, 'tr');
    expect(wrapper.find('[data-test="toast-action"]').exists()).toBe(false);
    const dismiss = wrapper.get('button[aria-label="Kapat"]');
    await dismiss.trigger('click');
    expect(wrapper.emitted('dismiss')).toEqual([[7]]);
    expect(missingAccessibleNames(wrapper.element as Element)).toEqual([]);
  });

  it('switches text with the active locale', () => {
    const wrapper = mountToast(
      { id: 1, key: 'toast.captureFailed', params: {}, action: null },
      'tr',
    );
    expect(wrapper.text()).toContain('Ekran yakalanamadı');
  });
});
