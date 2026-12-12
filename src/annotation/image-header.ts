export type ImageFormat = 'png' | 'jpeg' | 'webp';

export interface ImageHeader {
  format: ImageFormat;
  width: number;
  height: number;
}

export class ImageRejected extends Error {
  override readonly name = 'ImageRejected';
  readonly reason: 'format' | 'size' | 'decode' | 'limit';

  constructor(reason: ImageRejected['reason'], options?: ErrorOptions) {
    super(`image rejected: ${reason}`, options);
    this.reason = reason;
  }
}

const PNG_START = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13];
const JPEG_START = [0xff, 0xd8];
const VP8_START_CODE = [0x9d, 0x01, 0x2a];
const VP8L_SIGNATURE = 0x2f;

const START_OF_FRAME = { first: 0xc0, last: 0xcf };
const NOT_A_FRAME: ReadonlySet<number> = new Set([0xc4, 0xc8, 0xcc]);
const TEMPORARY = 0x01;
const RESTART = { first: 0xd0, last: 0xd7 };
const START_OF_PIXELS = 0xda;
const NEVER_BEFORE_PIXELS: ReadonlySet<number> = new Set([0x00, 0xd8, 0xd9]);

type Size = Omit<ImageHeader, 'format'>;

function startsWith(view: DataView, expected: readonly number[], at = 0): boolean {
  return (
    view.byteLength >= at + expected.length &&
    expected.every((byte, i) => view.getUint8(at + i) === byte)
  );
}

function hasText(view: DataView, text: string, at: number): boolean {
  return startsWith(
    view,
    [...text].map((c) => c.charCodeAt(0)),
    at,
  );
}

function pngSize(view: DataView): Size | null {
  if (!hasText(view, 'IHDR', PNG_START.length) || view.byteLength < 24) return null;
  return { width: view.getUint32(16), height: view.getUint32(20) };
}

function within(marker: number, range: { first: number; last: number }): boolean {
  return marker >= range.first && marker <= range.last;
}

function jpegSize(view: DataView): Size | null {
  let at = JPEG_START.length;
  let size: Size | null = null;
  while (at + 4 <= view.byteLength) {
    if (view.getUint8(at) !== 0xff) return null;
    const marker = view.getUint8(at + 1);
    if (marker === 0xff) {
      at += 1;
      continue;
    }
    if (marker === TEMPORARY || within(marker, RESTART)) {
      at += 2;
      continue;
    }
    if (marker === START_OF_PIXELS) return size;
    if (NEVER_BEFORE_PIXELS.has(marker)) return null;
    const length = view.getUint16(at + 2);
    if (length < 2) return null;
    if (within(marker, START_OF_FRAME) && !NOT_A_FRAME.has(marker)) {
      if (size || length < 8 || at + 9 > view.byteLength) return null;
      size = { width: view.getUint16(at + 7), height: view.getUint16(at + 5) };
    }
    at += 2 + length;
  }
  return size;
}

function uint24(view: DataView, at: number): number {
  return view.getUint16(at, true) + view.getUint8(at + 2) * 0x10000;
}

function webpSize(view: DataView): Size | null {
  if (hasText(view, 'VP8X', 12) && view.byteLength >= 30) {
    return { width: uint24(view, 24) + 1, height: uint24(view, 27) + 1 };
  }
  if (hasText(view, 'VP8L', 12) && view.byteLength >= 25) {
    const sizeAndVersion = view.getUint32(21, true);
    if (view.getUint8(20) !== VP8L_SIGNATURE || sizeAndVersion >>> 29 !== 0) return null;
    return {
      width: (sizeAndVersion & 0x3fff) + 1,
      height: ((sizeAndVersion >>> 14) & 0x3fff) + 1,
    };
  }
  if (hasText(view, 'VP8 ', 12) && view.byteLength >= 30) {
    const isKeyFrame = (view.getUint8(20) & 1) === 0;
    if (!isKeyFrame || !startsWith(view, VP8_START_CODE, 23)) return null;
    return {
      width: view.getUint16(26, true) & 0x3fff,
      height: view.getUint16(28, true) & 0x3fff,
    };
  }
  return null;
}

function formatOf(view: DataView): ImageFormat | null {
  if (startsWith(view, PNG_START)) return 'png';
  if (startsWith(view, JPEG_START)) return 'jpeg';
  return hasText(view, 'RIFF', 0) && hasText(view, 'WEBP', 8) ? 'webp' : null;
}

const sizeReaders = { png: pngSize, jpeg: jpegSize, webp: webpSize };

export function readImageHeader(bytes: Uint8Array): ImageHeader | null {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const format = formatOf(view);
  const size = format && sizeReaders[format](view);
  if (!format || !size || size.width < 1 || size.height < 1) return null;
  return { format, ...size };
}
