import { vi } from 'vitest';

export function bitmapOf(width: number, height: number): ImageBitmap {
  return { width, height, close: vi.fn() };
}

function decoded(base64: string): Uint8Array<ArrayBuffer> {
  return Uint8Array.from(atob(base64), (c) => c.charCodeAt(0));
}

export const ENCODED_SIZE = { width: 37, height: 23 };
export const encodedImages = {
  png: decoded(
    'iVBORw0KGgoAAAANSUhEUgAAACUAAAAXCAIAAAADThHyAAAACXBIWXMAAAABAAAAAQBPJcTWAAAAJklEQVR4nGP8x0BXwEJf60btG7Vv1L5R+0btG7Vv1L5R+0btIwAAymcBWKm5oYcAAAAASUVORK5CYII=',
  ),
  jpeg: decoded(
    '/9j/4AAQSkZJRgABAgAAAQABAAD//gAQTGF2YzYyLjExLjEwMAD/2wBDAAgEBAQEBAUFBQUFBQYGBgYGBgYGBgYGBgYHBwcICAgHBwcGBgcHCAgICAkJCQgICAgJCQoKCgwMCwsODg4RERT/xABNAAEBAAAAAAAAAAAAAAAAAAAABgEBAQEAAAAAAAAAAAAAAAAAAAYHEAEAAAAAAAAAAAAAAAAAAAAAEQEAAAAAAAAAAAAAAAAAAAAA/8AAEQgAFwAlAwEiAAIRAAMRAP/aAAwDAQACEQMRAD8AiwEm38AAAAAAAAAB/9k=',
  ),
  webpLossy: decoded(
    'UklGRk4AAABXRUJQVlA4IEIAAABQAwCdASolABcAPpFGnkslo6KhpWgAsBIJZwDO3oAAK/fDcAD+7tPf/2LOWwLx//7nA/7nA/7nA/jbB+29aoAAAAA=',
  ),
  webpLossless: decoded('UklGRhwAAABXRUJQVlA4TA8AAAAvJIAFAAcQ9Y/+ByKi/wEA'),
  webpExtended: decoded(
    'UklGRnIAAABXRUJQVlA4WAoAAAAQAAAAJAAAFgAAQUxQSAoAAAABB9C/iAhERP8DVlA4IEIAAABQAwCdASolABcAPpFGnkslo6KhpWgAsBIJZwDO3oAAK/fDcAD+7qY//2LOWwLx//7nA/7nA/7nA/jbB+29aoAAAAA=',
  ),
} as const;

const ascii = (text: string): number[] => [...text].map((c) => c.charCodeAt(0));
const bigEndian = (value: number, bytes: number): number[] =>
  Array.from({ length: bytes }, (_, i) => Math.floor(value / 256 ** (bytes - 1 - i)) % 256);
const littleEndian = (value: number, bytes: number): number[] => bigEndian(value, bytes).reverse();

export function pngHeader(width: number, height: number): Uint8Array<ArrayBuffer> {
  return Uint8Array.from([
    ...[0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a],
    ...bigEndian(13, 4),
    ...ascii('IHDR'),
    ...bigEndian(width, 4),
    ...bigEndian(height, 4),
    ...[8, 6, 0, 0, 0],
  ]);
}

export function jpegSegment(marker: number, payload: readonly number[]): number[] {
  return [0xff, marker, ...bigEndian(payload.length + 2, 2), ...payload];
}

export function jpegFrame(marker: number, width: number, height: number): number[] {
  return jpegSegment(marker, [8, ...bigEndian(height, 2), ...bigEndian(width, 2), 1, 1, 0x11, 0]);
}

export function jpegOf(...parts: readonly (readonly number[])[]): Uint8Array<ArrayBuffer> {
  return Uint8Array.from([0xff, 0xd8, ...parts.flat()]);
}

export function webpHeader(width: number, height: number): Uint8Array<ArrayBuffer> {
  return Uint8Array.from([
    ...ascii('RIFF'),
    ...littleEndian(22, 4),
    ...ascii('WEBPVP8X'),
    ...littleEndian(10, 4),
    ...[0, 0, 0, 0],
    ...littleEndian(width - 1, 3),
    ...littleEndian(height - 1, 3),
  ]);
}
