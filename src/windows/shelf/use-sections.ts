import { shallowRef } from 'vue';
import { useI18n } from 'vue-i18n';
import { invokeCommand } from '../../ipc/commands';
import { shownError } from '../../ipc/errors';
import type { CommandErrorView, ErrorCode, ShelfSectionView } from '../../ipc/types';

export interface Naming {
  section: number | null;
  item: number | null;
}

export interface SectionsHost {
  failed(text: string): void;
  created(id: number, item: number | null): void;
  deleted(id: number): void;
}

const USER_OUTCOMES: ReadonlySet<ErrorCode> = new Set([
  'invalid-input',
  'not-found',
  'history-failed',
]);

export function useSections(host: SectionsHost) {
  const { t } = useI18n();
  const sections = shallowRef<readonly ShelfSectionView[]>([]);
  const naming = shallowRef<Naming | null>(null);
  const nameError = shallowRef<string | null>(null);
  let isChanging = false;

  const textOf = ({ code, messageKey }: CommandErrorView): string =>
    t(code === 'invalid-input' ? messageKey : 'shelf.error.section');

  async function change(
    command: () => Promise<ShelfSectionView[]>,
    refused: (text: string) => void,
  ): Promise<boolean> {
    if (isChanging) return false;
    isChanging = true;
    try {
      sections.value = await command();
      return true;
    } catch (e) {
      refused(textOf(shownError('shelf', e, USER_OUTCOMES)));
      return false;
    } finally {
      isChanging = false;
    }
  }

  function startNaming(next: Naming): void {
    nameError.value = null;
    naming.value = next;
  }

  function stopNaming(): void {
    nameError.value = null;
    naming.value = null;
  }

  async function saveName(name: string): Promise<void> {
    const turn = naming.value;
    if (turn === null || isChanging) return;
    const { section, item } = turn;
    nameError.value = null;
    const isSaved = await change(
      () =>
        section === null
          ? invokeCommand('shelf_section_create', { name })
          : invokeCommand('shelf_section_rename', { id: section, name }),
      (text) => {
        if (naming.value === turn) nameError.value = text;
      },
    );
    if (!isSaved || naming.value !== turn) return;
    stopNaming();
    const newest = sections.value.at(-1);
    if (section === null && newest) host.created(newest.id, item);
  }

  async function moveSection(id: number, by: 1 | -1): Promise<void> {
    const index = sections.value.findIndex((section) => section.id === id) + by;
    await change(() => invokeCommand('shelf_section_move', { id, index }), host.failed);
  }

  async function deleteSection(id: number): Promise<void> {
    const command = () => invokeCommand('shelf_section_delete', { id });
    if (await change(command, host.failed)) host.deleted(id);
  }

  return {
    sections,
    naming,
    nameError,
    startNaming,
    stopNaming,
    saveName,
    moveSection,
    deleteSection,
  };
}
