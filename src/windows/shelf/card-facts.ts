import type { ShelfItem } from '../../ipc/types';

export type CardLayout = 'card' | 'row';
export type CardFace = 'text' | 'code' | 'link' | 'image' | 'color' | 'file' | 'masked';

const MINUTE_MS = 60_000;
const HOUR_MS = 60 * MINUTE_MS;
const DAY_MS = 24 * HOUR_MS;
const HOST = /^[a-z][a-z\d+.-]*:\/\/(?:[^/?#]*@)?([^/?#]+)/i;
const NAME_CHARS = 80;
const MAX_ENDING_CHARS = 4;
const KILOBYTE = 1000;
const SIZE_UNITS = ['kilobyte', 'megabyte', 'gigabyte', 'terabyte'] as const;

const TALL_ROW = 80;
const LOW_ROW = 60;
const ROW_LINES = 2;
const DEFAULT_SIDE = 200;
const DEFAULT_LINES = 5;
const TWO_LINE_TITLE_SIDE = 176;
const CARD_CHROME = 73;
const CODE_PADDING = 20;
const TEXT_LINE = 14 * 1.45;
const CODE_LINE = 12 * 1.45;

const tallFaces: ReadonlySet<CardFace> = new Set(['text', 'code', 'image']);

export function faceOf({ kind, masked }: ShelfItem): CardFace {
  if (masked) return 'masked';
  if (kind === 'richText') return 'text';
  return kind === 'screenshot' ? 'image' : kind;
}

export function kindKey({ kind, sensitive }: ShelfItem): string {
  if (sensitive) return `shelf.sensitive.${sensitive}`;
  return `shelf.kind.${kind === 'richText' ? 'text' : kind}`;
}

export function rowHeight(item: ShelfItem): number {
  return tallFaces.has(faceOf(item)) ? TALL_ROW : LOW_ROW;
}

export function wholeLines(face: CardFace, layout: CardLayout, side: number): number {
  if (layout === 'row') return ROW_LINES;
  const isCode = face === 'code';
  const room = side - CARD_CHROME - (isCode ? CODE_PADDING : 0);
  const fitting = Math.floor(room / (isCode ? CODE_LINE : TEXT_LINE));
  return side > DEFAULT_SIDE ? fitting : Math.min(fitting, DEFAULT_LINES);
}

export function titleLines(side: number): number {
  return side < TWO_LINE_TITLE_SIDE ? 1 : 2;
}

export function age(usedAt: number, now: number): { key: string; n: number } {
  const elapsed = now - usedAt;
  if (elapsed < MINUTE_MS) return { key: 'time.justNow', n: 0 };
  if (elapsed < HOUR_MS) return { key: 'time.minutesAgo', n: Math.floor(elapsed / MINUTE_MS) };
  if (elapsed < DAY_MS) return { key: 'time.hoursAgo', n: Math.floor(elapsed / HOUR_MS) };
  return { key: 'time.daysAgo', n: Math.floor(elapsed / DAY_MS) };
}

export function hostOf(address: string): string {
  return HOST.exec(address)?.[1] ?? address;
}

export function fileEnding(name: string): string | null {
  const dot = name.lastIndexOf('.');
  const ending = name.slice(dot + 1);
  if (dot < 1 || ending === '' || ending.length > MAX_ENDING_CHARS) return null;
  return ending.toLocaleUpperCase('en');
}

export function fileSize(bytes: number, locale: string): string {
  let size = bytes / KILOBYTE;
  let step = 0;
  while (size >= KILOBYTE && step < SIZE_UNITS.length - 1) {
    size /= KILOBYTE;
    step += 1;
  }
  const format = { style: 'unit', unit: SIZE_UNITS[step], maximumFractionDigits: 1 } as const;
  return new Intl.NumberFormat(locale, format).format(size);
}

export function shortText(text: string): string {
  return [...text.replace(/\s+/g, ' ').trim()].slice(0, NAME_CHARS).join('');
}
