import { clearMocks, mockConvertFileSrc } from '@tauri-apps/api/mocks';
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { createAppI18n, type AppLocale } from '../../../../src/i18n';
import type { PictureState } from '../../../../src/ipc/types';
import { providePlatform } from '../../../../src/windows/platform';
import PreviewPane from '../../../../src/windows/shelf/components/PreviewPane.vue';
import { accessibleName, missingAccessibleNames } from '../../../setup/a11y';
import {
  imageItem,
  maskedItem,
  picturePreview,
  shelfItem,
  shelfPreview,
} from '../../../setup/shelf-window';

type Props = InstanceType<typeof PreviewPane>['$props'];

let wrapper: VueWrapper;

beforeEach(() => mockConvertFileSrc('macos'));
afterEach(() => {
  wrapper.unmount();
  clearMocks();
});

function pane(over: Partial<Props> = {}, locale: AppLocale = 'en'): void {
  wrapper = mount(PreviewPane, {
    props: {
      item: shelfItem(),
      content: shelfPreview(),
      picture: 'loading',
      revealedText: null,
      status: null,
      queued: null,
      place: 3,
      total: 120,
      ...over,
    },
    global: { plugins: [createAppI18n(locale), providePlatform('macos')] },
    attachTo: document.body,
  });
}

const buttons = (): string[] =>
  wrapper.findAll('button').map(({ element }) => accessibleName(element));
const facts = (): Record<string, string> =>
  Object.fromEntries(
    wrapper
      .findAll('dt')
      .map((name) => [name.text(), name.element.nextElementSibling?.textContent?.trim() ?? '']),
  );

describe('what the preview shows', () => {
  it('names a picture, its facts and its actions', () => {
    const item = imageItem({ kind: 'screenshot', app: 'Safari', bytes: 1_234_000 });
    pane({ item, content: picturePreview('done', 'words') });
    expect(wrapper.attributes('aria-label')).toBe('Screenshot, Safari');
    expect(wrapper.get('img').attributes('alt')).toBe('Screenshot, 1120 × 680');
    expect(wrapper.text()).toContain('3 of 120');
    expect(facts()).toMatchObject({
      Kind: 'Screenshot',
      App: 'Safari',
      Size: '1.2 MB',
      Dimensions: '1120 × 680',
      Format: 'PNG',
    });
    expect(facts().Saved).toMatch(/2026/);
    expect(buttons().sort()).toEqual(
      [
        'Add to queue',
        'Close',
        'Copy text',
        'Delete',
        'Open in editor',
        'Paste',
        'Paste as plain text',
        'Pin',
      ].sort(),
    );
    expect(missingAccessibleNames(document.body)).toEqual([]);
  });

  it.each<[string, Partial<Props>, string, Record<string, string>]>([
    [
      'a text',
      { item: shelfItem({ chars: 2000, bytes: 2100 }) },
      'Meeting notes of the whole week',
      { Kind: 'Text', Size: '2000 characters' },
    ],
    [
      'a link with its title',
      {
        item: shelfItem({ kind: 'link', title: 'A site', preview: 'https://a.example' }),
        content: shelfPreview({ text: 'https://a.example/whole' }),
      },
      'A site',
      { Kind: 'Link' },
    ],
    [
      'files by their names',
      {
        item: shelfItem({ kind: 'file', preview: 'a.pdf', fileCount: 2 }),
        content: shelfPreview({ text: 'a.pdf\nb.png' }),
        status: { id: 1, missing: false, bytes: 5000 },
      },
      'b.png',
      { Kind: 'File', Size: '5 kB' },
    ],
    [
      'a missing file',
      {
        item: shelfItem({ kind: 'file', preview: 'a.pdf', fileCount: 1 }),
        status: { id: 1, missing: true, bytes: null },
      },
      'Missing',
      { Format: 'PDF' },
    ],
    ['the text of the card before the answer', { content: null }, 'Meeting notes', { Saved: '' }],
  ])('shows %s', (_name, over, text, expected) => {
    pane(over);
    expect(wrapper.text()).toContain(text);
    expect(facts()).toMatchObject(expected);
    expect(wrapper.find('a').exists()).toBe(false);
  });

  it('shows markup as text and says when the text was cut', () => {
    pane({ content: shelfPreview({ text: '<img src=x><b>bold</b>', textCut: true }) });
    expect(wrapper.text()).toContain('<img src=x><b>bold</b>');
    expect(wrapper.findAll('img, b')).toHaveLength(0);
    expect(wrapper.text()).toContain('Only the first 20,000 characters are shown.');
  });

  it('tells nothing of a masked item but its kind and its end', () => {
    const item = maskedItem();
    pane({ item, content: shelfPreview({ item, text: null }) });
    expect(wrapper.text()).toContain('•••• 42');
    expect(wrapper.text()).toContain('Hold ⌥ to reveal');
    expect(facts()).not.toHaveProperty('Size');
  });
});

describe('the text in a picture', () => {
  const block = () => wrapper.find('[aria-label="Text in image"]');

  it.each<[PictureState, string, string]>([
    ['reading', 'Reading text…', 'Metin okunuyor…'],
    ['empty', 'No text found', 'Metin bulunamadı'],
    ['failed', 'Text could not be read', 'Metin okunamadı'],
    ['off', 'Text reading is off', 'Metin okuma kapalı'],
    ['hidden', 'Hidden: it looks like a secret', 'Gizlendi: sır gibi görünüyor'],
  ])('says %s in both languages and offers no copy', (state, en, tr) => {
    pane({ item: imageItem(), content: picturePreview(state) });
    expect(block().text()).toContain(en);
    expect(buttons()).not.toContain('Copy text');
    wrapper.unmount();
    pane({ item: imageItem(), content: picturePreview(state) }, 'tr');
    expect(wrapper.text()).toContain(tr);
  });

  it('shows the words with a button that copies them', async () => {
    pane({ item: imageItem(), content: picturePreview('done', 'words') });
    expect(block().text()).toContain('words');
    await block().get('button').trigger('click');
    expect(wrapper.emitted('press')).toEqual([[{ kind: 'copyText' }]]);
  });

  it('is not there for an item that is no picture', () => {
    pane();
    expect(block().exists()).toBe(false);
  });

  it('opens the settings with the words that say it is off', async () => {
    pane({ item: imageItem(), content: picturePreview('off') });
    await wrapper.get('[role="link"]').trigger('click');
    expect(wrapper.emitted('settings')).toHaveLength(1);
  });
});

describe('the picture', () => {
  const thumb = () => wrapper.find('img[src$="/thumb"]');
  const full = () => wrapper.find('img[src$="/image"]');
  const isBusy = () => wrapper.find('[aria-busy="true"]').exists();

  it('keeps the thumb until the whole picture is there', async () => {
    pane({ item: imageItem(), picture: 'waiting' });
    expect([thumb().exists(), full().exists(), isBusy()]).toEqual([true, false, true]);
    await wrapper.setProps({ picture: 'loading' });
    expect([thumb().exists(), full().exists(), isBusy()]).toEqual([true, true, true]);
    await full().trigger('load');
    await flushPromises();
    expect(wrapper.emitted('shown')).toHaveLength(1);
    await wrapper.setProps({ picture: 'shown' });
    expect([thumb().exists(), full().exists(), isBusy()]).toEqual([false, true, false]);
  });

  it('keeps the thumb and the actions when the whole picture cannot be shown', async () => {
    pane({ item: imageItem() });
    await full().trigger('error');
    expect(wrapper.emitted('failed')).toHaveLength(1);
    await wrapper.setProps({ picture: 'failed' });
    expect([thumb().exists(), full().exists(), isBusy()]).toEqual([true, false, false]);
    expect(wrapper.text()).toContain('Picture could not be opened');
    expect(buttons()).toContain('Paste');
  });
});
