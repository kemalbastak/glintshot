import type { PictureState, ShelfItem, ShelfPreview } from '../../ipc/types';
import { faceOf } from './card-facts';

const LONG_RATIO = 8;

export type PictureShape = 'whole' | 'tall' | 'wide';

export const isPicture = (item: ShelfItem): boolean => faceOf(item) === 'image';

export function pictureNote(
  content: ShelfPreview | null,
): `shelf.preview.${Exclude<PictureState, 'done'>}` | null {
  const state = content?.picture?.state ?? 'done';
  return state === 'done' ? null : `shelf.preview.${state}`;
}

export function pictureShape({ width, height }: ShelfItem): PictureShape {
  if (!width || !height) return 'whole';
  if (height > width * LONG_RATIO) return 'tall';
  return width > height * LONG_RATIO ? 'wide' : 'whole';
}
