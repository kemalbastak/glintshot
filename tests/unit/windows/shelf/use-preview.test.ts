import { flushPromises } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { ShelfFrameView, ShelfPreview } from '../../../../src/ipc/types';
import {
  held,
  imageItem,
  maskedItem,
  picturePreview,
  refusal,
  shelfItem,
  shelfItems,
  shelfPage,
  shelfPreview,
  shelfWindow,
} from '../../../setup/shelf-window';

let shelf: ReturnType<typeof shelfWindow>;

beforeEach(() => {
  shelf = shelfWindow();
});

afterEach(() => {
  shelf.close();
  vi.useRealTimers();
});

const pane = (): string => shelf.pane()?.textContent ?? '';
const throws = (code: Parameters<typeof refusal>[0]) => () => {
  throw refusal(code);
};
const images = (count: number) =>
  shelfPage(Array.from({ length: count }, (_, index) => imageItem({ id: index + 1 })));
const frame = (over: Partial<ShelfFrameView> = {}): ShelfFrameView => ({
  position: 'bottom',
  size: 300,
  min: 220,
  max: 640,
  ...over,
});

function fakeTimers(): void {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'performance'] });
}

async function elapse(ms: number): Promise<void> {
  await vi.advanceTimersByTimeAsync(ms);
  await flushPromises();
}

describe('opening and closing the preview', () => {
  it('asks for the larger window and for the item at the same time', async () => {
    await shelf.open({ page: images(3) });
    const larger = held<ShelfFrameView>();
    shelf.responses.shelf_preview_frame = () => larger.promise;
    await shelf.press(' ');
    expect(shelf.frames()).toEqual([true]);
    expect(shelf.previewed()).toEqual([1]);
    expect(shelf.fullPicture()?.getAttribute('src')).toBe('glintshot://localhost/clip/1/image');
  });

  it.each([' ', 'Escape'])(
    'closes with "%s", gives the window back and keeps the shelf',
    async (key) => {
      await shelf.open({ page: images(3) });
      await shelf.press(' ');
      await shelf.press(key);
      expect(shelf.pane()).toBeNull();
      expect(shelf.fullPicture()).toBeNull();
      expect(shelf.frames()).toEqual([true, false]);
      expect(shelf.callsTo('shelf_close')).toEqual([]);
    },
  );

  it('closes when the shelf moves to another edge, not when it is told a size', async () => {
    await shelf.open();
    await shelf.press(' ');
    shelf.events.emitTo('shelf', 'shelf:moved', frame({ size: 320 }));
    await flushPromises();
    expect(shelf.pane()).not.toBeNull();
    const moved = frame({ position: 'left', size: 380 });
    shelf.responses.shelf_preview_frame = () => moved;
    shelf.events.emitTo('shelf', 'shelf:moved', moved);
    await flushPromises();
    expect(shelf.pane()).toBeNull();
  });

  it('is gone with the shelf and asks nothing of a window that is closed', async () => {
    await shelf.open({ page: images(3) });
    await shelf.press(' ');
    await shelf.hide(1, false);
    expect(shelf.pane()).toBeNull();
    expect(shelf.frames()).toEqual([true]);
    await shelf.show(2);
    expect(shelf.pane()).toBeNull();
  });

  it('sends one window size at a time and ends with the last one', async () => {
    await shelf.open();
    const calls = [held<ShelfFrameView>(), held<ShelfFrameView>()];
    let asked = 0;
    shelf.responses.shelf_preview_frame = () => calls[asked++]?.promise;
    for (let press = 0; press < 4; press += 1) await shelf.press(' ');
    expect(shelf.frames()).toEqual([true]);
    await calls[0]?.answer(frame());
    expect(shelf.frames()).toEqual([true, false]);
    await calls[1]?.answer(frame());
    expect(shelf.frames()).toEqual([true, false]);
  });

  it('closes again and says so when the window cannot grow', async () => {
    await shelf.open();
    shelf.responses.shelf_preview_frame = throws('internal');
    await shelf.press(' ');
    expect(shelf.pane()).toBeNull();
    expect(shelf.frames()).toEqual([true]);
    expect(shelf.alert()).toBe("Couldn't open the preview. Try again.");
  });

  it('opens nothing without an item', async () => {
    await shelf.open({ page: shelfPage([]) });
    await shelf.press(' ');
    expect(shelf.frames()).toEqual([]);
    expect(shelf.pane()).toBeNull();
  });
});

describe('walking through the items', () => {
  const opened = async (): Promise<void> => {
    await shelf.open({ page: images(40) });
    fakeTimers();
    await shelf.press(' ');
  };

  it('asks for each item at once when the steps are 100 ms apart', async () => {
    await opened();
    for (const id of [2, 3, 4]) {
      await elapse(100);
      await shelf.press('ArrowRight');
      expect(shelf.previewed().at(-1)).toBe(id);
      expect(shelf.fullPicture()?.src).toContain(`/clip/${id}/image`);
    }
    expect(shelf.previewed()).toEqual([1, 2, 3, 4]);
  });

  it('asks for nothing while an arrow is held and once 100 ms after it', async () => {
    await opened();
    await elapse(100);
    await shelf.press('ArrowRight');
    expect(shelf.previewed()).toEqual([1, 2]);
    for (let repeat = 0; repeat < 30; repeat += 1) {
      await elapse(33);
      await shelf.press('ArrowRight', { repeat: true });
      expect(shelf.fullPicture()).toBeNull();
    }
    expect(shelf.previewed()).toEqual([1, 2]);
    await elapse(99);
    expect(shelf.previewed()).toEqual([1, 2]);
    await elapse(1);
    expect(shelf.previewed()).toEqual([1, 2, 32]);
    expect(shelf.fullPicture()?.src).toContain('/clip/32/image');
    await elapse(1000);
    expect(shelf.previewed()).toHaveLength(3);
  });

  it('asks for nothing when the preview is closed before the arrow rests', async () => {
    await opened();
    await elapse(100);
    await shelf.press('ArrowRight');
    await elapse(33);
    await shelf.press('ArrowRight');
    await shelf.press(' ');
    await elapse(1000);
    expect(shelf.previewed()).toEqual([1, 2]);
  });
});

describe('answers that come late', () => {
  it('drops the answer of an item that is no longer shown', async () => {
    await shelf.open();
    const answers = [held<ShelfPreview>(), held<ShelfPreview>()];
    let asked = 0;
    shelf.responses.shelf_preview = () => answers[asked++]?.promise;
    await shelf.press(' ');
    await shelf.press('ArrowRight');
    await answers[1]?.answer(shelfPreview({ text: 'the second text' }));
    await answers[0]?.answer(shelfPreview({ text: 'the first text' }));
    expect(pane()).toContain('the second text');
    expect(pane()).not.toContain('the first text');
  });

  it('drops the refusal of an item that is no longer shown', async () => {
    await shelf.open();
    const first = held<ShelfPreview>();
    shelf.responses.shelf_preview = ({ id }) => (id === 1 ? first.promise : shelfPreview());
    await shelf.press(' ');
    await shelf.press('ArrowRight');
    await first.fail('history-failed');
    expect(shelf.alert()).toBeNull();
  });

  it('ignores a picture that loads after the next one was chosen', async () => {
    await shelf.open({ page: images(2) });
    await shelf.press(' ');
    const first = shelf.fullPicture();
    await shelf.press('ArrowRight');
    first?.dispatchEvent(new Event('load'));
    first?.dispatchEvent(new Event('error'));
    await flushPromises();
    const busy = shelf.pane()?.querySelectorAll('[aria-busy="true"]');
    expect(busy).toHaveLength(1);
  });

  it('asks again when the text of the shown picture was read, not for another one', async () => {
    await shelf.open({ page: images(2) });
    shelf.responses.shelf_preview = () => picturePreview('reading');
    await shelf.press(' ');
    await shelf.textRead(2);
    expect(shelf.previewed()).toEqual([1]);
    expect(shelf.previewStatus()).toContain('Reading text…');
    shelf.responses.shelf_preview = () => picturePreview('done', 'words in the picture');
    await shelf.textRead(1);
    expect(shelf.previewed()).toEqual([1, 1]);
    expect(pane()).toContain('words in the picture');
    expect(shelf.previewStatus()).toBe('1 of 2');
    await shelf.press(' ');
    await shelf.textRead(1);
    expect(shelf.previewed()).toHaveLength(2);
  });
});

describe('an item that goes away', () => {
  it('shows the next item after a delete and closes after the last one', async () => {
    await shelf.open({ page: shelfPage(shelfItems(2)) });
    await shelf.press(' ');
    await shelf.press('Backspace', { metaKey: true });
    expect(shelf.selected()).toBe(2);
    expect(shelf.pane()).not.toBeNull();
    expect(shelf.previewStatus()).toBe('1 of 1');
    await shelf.press('Backspace', { metaKey: true });
    expect(shelf.pane()).toBeNull();
    expect(shelf.frames()).toEqual([true, false]);
  });

  it('shows the next item when the item was deleted elsewhere', async () => {
    await shelf.open({ page: shelfPage(shelfItems(2)) });
    shelf.responses.shelf_preview = ({ id }) => {
      if (id === 1) throw refusal('not-found');
      return shelfPreview({ text: 'the second text' });
    };
    await shelf.press(' ');
    expect(shelf.options()).toEqual([2]);
    expect(pane()).toContain('the second text');
  });

  it('keeps the item and what the card knows when reading it fails', async () => {
    await shelf.open();
    shelf.responses.shelf_preview = throws('history-failed');
    await shelf.press(' ');
    expect(shelf.options()).toEqual([1, 2, 3]);
    expect(pane()).toContain('Item 1');
    expect(shelf.alert()).toBe("Couldn't open the preview. Try again.");
  });
});

describe('a masked item', () => {
  it('is shown only while Option is down and the next one is masked again', async () => {
    const page = shelfPage([maskedItem({ id: 1 }), maskedItem({ id: 2 })]);
    await shelf.open({ page });
    shelf.responses.shelf_preview = () => shelfPreview({ item: maskedItem(), text: null });
    shelf.responses.shelf_reveal = () => ({ text: 'SENTINEL' });
    await shelf.press(' ');
    expect(pane()).toContain('•••• 42');
    expect(document.body.innerHTML).not.toContain('SENTINEL');
    await shelf.press('Alt', { altKey: true });
    expect(pane()).toContain('SENTINEL');
    await shelf.release('Alt');
    expect(document.body.innerHTML).not.toContain('SENTINEL');
    await shelf.press('Alt', { altKey: true });
    await shelf.press('ArrowRight');
    expect(document.body.innerHTML).not.toContain('SENTINEL');
    expect(shelf.callsTo('shelf_reveal')).toEqual([{ id: 1 }, { id: 1 }]);
  });
});

describe('opening a picture in the editor', () => {
  it('works with Command E in the list and with E and the button in the preview', async () => {
    shelf.responses.shelf_edit = () => ({ kind: 'opened' });
    await shelf.open({ page: images(1) });
    await shelf.press('e', { metaKey: true });
    await shelf.press(' ');
    await shelf.press('e');
    await shelf.click('Open in editor');
    expect(shelf.callsTo('shelf_edit')).toEqual([{ id: 1 }, { id: 1 }, { id: 1 }]);
  });

  it('does nothing for a text', async () => {
    await shelf.open();
    await shelf.press('e', { metaKey: true });
    await shelf.press(' ');
    await shelf.press('e');
    expect(() => shelf.control('Open in editor')).toThrow();
    expect(shelf.callsTo('shelf_edit')).toEqual([]);
  });

  it.each([
    ['stays quiet when the editors are at their limit', () => ({ kind: 'limit' }), null],
    [
      'says when the picture cannot be read',
      throws('history-failed'),
      'Picture could not be opened',
    ],
  ])('%s', async (_name, answer, alert) => {
    await shelf.open({ page: images(1) });
    shelf.responses.shelf_edit = answer;
    await shelf.press(' ');
    await shelf.press('e');
    expect(shelf.pane()).not.toBeNull();
    expect(shelf.alert()).toBe(alert);
  });
});

describe('copying the text', () => {
  const copy = () => shelf.press('c', { metaKey: true });

  it('copies the text of a picture, and nothing while it has none', async () => {
    await shelf.open({ page: images(2) });
    shelf.responses.shelf_preview = ({ id }) =>
      id === 1 ? picturePreview('done', 'words') : picturePreview('empty');
    await shelf.press(' ');
    await copy();
    expect(shelf.callsTo('shelf_copy_text')).toEqual([{ id: 1 }]);
    expect(shelf.announced()).toBe('Text copied');
    await shelf.press('ArrowRight');
    await copy();
    expect(shelf.callsTo('shelf_copy_text')).toHaveLength(1);
  });

  it('says when the text was not copied', async () => {
    await shelf.open({ page: shelfPage([shelfItem()]) });
    shelf.responses.shelf_copy_text = throws('clipboard-failed');
    await shelf.press(' ');
    await copy();
    expect(shelf.alert()).toBe("Couldn't copy this item. Try again.");
  });

  it('leaves a selection in the preview to the system', async () => {
    await shelf.open({ page: shelfPage([shelfItem()]) });
    await shelf.press(' ');
    const words = [...(shelf.pane()?.querySelectorAll('p') ?? [])].find(
      (node) => node.textContent === 'Meeting notes of the whole week',
    );
    document.getSelection()?.selectAllChildren(words as Node);
    expect((await copy()).defaultPrevented).toBe(false);
    expect(shelf.callsTo('shelf_copy_text')).toEqual([]);
    document.getSelection()?.removeAllRanges();
    expect((await copy()).defaultPrevented).toBe(true);
    expect(shelf.callsTo('shelf_copy_text')).toHaveLength(1);
  });
});
