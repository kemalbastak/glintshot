import type { ShelfSection } from '../../ipc/types';

export const SECTIONS: readonly ShelfSection[] = ['all', 'pinned', 'screenshots', 'links', 'code'];

export type EmptyState =
  'all' | 'off' | 'pinned' | 'screenshots' | 'screenshotsOff' | 'links' | 'code';

export type ListState =
  | { kind: 'blank' }
  | { kind: 'loading' }
  | { kind: 'failed' }
  | { kind: 'noResults'; section: ShelfSection; text: string }
  | { kind: 'empty'; why: EmptyState };

export type StateButton = 'retry' | 'clearSearch' | 'openSettings';

export interface Saving {
  savingAny: boolean;
  savingImages: boolean;
}

export function emptyList(
  section: ShelfSection,
  text: string,
  { savingAny, savingImages }: Saving,
): ListState {
  if (text.trim() !== '') return { kind: 'noResults', section, text };
  if (section === 'all' && !savingAny) return { kind: 'empty', why: 'off' };
  if (section === 'screenshots' && !savingImages) return { kind: 'empty', why: 'screenshotsOff' };
  return { kind: 'empty', why: section };
}

export function buttonOf(state: ListState): StateButton | null {
  if (state.kind === 'failed') return 'retry';
  if (state.kind === 'noResults') return 'clearSearch';
  const opensSettings =
    state.kind === 'empty' && (state.why === 'off' || state.why === 'screenshotsOff');
  return opensSettings ? 'openSettings' : null;
}
