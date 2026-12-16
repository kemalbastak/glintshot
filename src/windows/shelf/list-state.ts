import type { BuiltInSection, ShelfSection, ShelfSectionView } from '../../ipc/types';

const BUILT_IN: readonly BuiltInSection[] = ['all', 'pinned', 'screenshots', 'links', 'code'];

export const tabsOf = (sections: readonly ShelfSectionView[]): ShelfSection[] => [
  ...BUILT_IN,
  ...sections.map(({ id }) => ({ user: id })),
];

export const userOf = (section: ShelfSection): number | null =>
  typeof section === 'string' ? null : section.user;

export const keyOf = (section: ShelfSection): string =>
  typeof section === 'string' ? section : `user-${section.user}`;

export function nameOf(
  section: ShelfSection,
  sections: readonly ShelfSectionView[],
  t: (key: string) => string,
): string {
  if (typeof section === 'string') return t(`shelf.tab.${section}`);
  return sections.find(({ id }) => id === section.user)?.name ?? '';
}

export type EmptyState = BuiltInSection | 'off' | 'screenshotsOff' | 'section';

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
  return { kind: 'empty', why: typeof section === 'string' ? section : 'section' };
}

export function buttonOf(state: ListState): StateButton | null {
  if (state.kind === 'failed') return 'retry';
  if (state.kind === 'noResults') return 'clearSearch';
  const opensSettings =
    state.kind === 'empty' && (state.why === 'off' || state.why === 'screenshotsOff');
  return opensSettings ? 'openSettings' : null;
}
