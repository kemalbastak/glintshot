import { describe, expect, it } from 'vitest';
import { readImageHeader } from '../../../src/annotation/image-header';
import {
  ENCODED_SIZE,
  encodedImages,
  jpegFrame,
  jpegOf,
  jpegSegment,
  pngHeader,
  webpHeader,
} from '../../setup/images';

const SOF0 = 0xc0;

describe('readImageHeader', () => {
  it('reads the size of real png, jpeg and webp files', () => {
    const formats = Object.entries(encodedImages).map(([name, bytes]) => [
      name,
      readImageHeader(bytes),
    ]);
    expect(Object.fromEntries(formats)).toEqual({
      png: { format: 'png', ...ENCODED_SIZE },
      jpeg: { format: 'jpeg', ...ENCODED_SIZE },
      webpLossy: { format: 'webp', ...ENCODED_SIZE },
      webpLossless: { format: 'webp', ...ENCODED_SIZE },
      webpExtended: { format: 'webp', ...ENCODED_SIZE },
    });
  });

  it('reads sizes that need every byte of the field', () => {
    expect(readImageHeader(pngHeader(0x01020304, 0x05060708))).toEqual({
      format: 'png',
      width: 0x01020304,
      height: 0x05060708,
    });
    expect(readImageHeader(jpegOf(jpegFrame(SOF0, 0xfffe, 0x0102)))).toEqual({
      format: 'jpeg',
      width: 0xfffe,
      height: 0x0102,
    });
    expect(readImageHeader(webpHeader(0x010203, 0x1000000))).toEqual({
      format: 'webp',
      width: 0x010203,
      height: 0x1000000,
    });
  });

  it('reads a view that starts inside a larger buffer', () => {
    const { png } = encodedImages;
    const larger = new Uint8Array(png.length + 9);
    larger.set(png, 9);
    expect(readImageHeader(larger.subarray(9))).toEqual({ format: 'png', ...ENCODED_SIZE });
  });

  it('takes every jpeg frame marker and no other marker for the size', () => {
    const notFrames = new Set([0xc4, 0xc8, 0xcc]);
    for (let marker = 0xc0; marker <= 0xcf; marker += 1) {
      const header = readImageHeader(jpegOf(jpegFrame(marker, 30, 20), jpegFrame(SOF0, 50, 40)));
      const size = notFrames.has(marker) ? { width: 50, height: 40 } : { width: 30, height: 20 };
      expect(header, marker.toString(16)).toEqual({ format: 'jpeg', ...size });
    }
  });

  it('skips jpeg segments with a thumbnail, fill bytes and markers without a length', () => {
    const thumbnail = [0xff, 0xd8, ...jpegFrame(SOF0, 8, 8)];
    const bytes = jpegOf(
      jpegSegment(0xe1, thumbnail),
      [0xff, 0x01],
      [0xff, 0xff, 0xff],
      [...jpegFrame(0xc2, 640, 480)],
    );
    expect(readImageHeader(bytes)).toEqual({ format: 'jpeg', width: 640, height: 480 });
  });

  it('refuses a jpeg without a size before its pixels', () => {
    const frame = jpegFrame(SOF0, 30, 20);
    for (const bytes of [
      jpegOf(jpegSegment(0xda, [0]), frame),
      jpegOf([0xff, 0xd9], frame),
      jpegOf([0xff, 0xe0, 0, 1], frame),
      jpegOf([0x00], frame),
      jpegOf([0xff, 0xff, 0xff]),
    ]) {
      expect(readImageHeader(bytes)).toBeNull();
    }
  });

  it('refuses other formats and empty sizes', () => {
    const text = (value: string) => new TextEncoder().encode(value);
    const animated = encodedImages.webpLossy.slice();
    animated[20] = (animated[20] as number) | 1;
    for (const bytes of [
      new Uint8Array(0),
      text('GIF89a%%%%%%%%%%%%%%%%%%%%%%%%%%%%'),
      text('<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9"/>'),
      text('RIFF1234WAVEfmt 12345678901234567890'),
      text('RIFF1234WEBPJUNK12345678901234567890'),
      pngHeader(0, 5),
      pngHeader(5, 0),
      jpegOf(jpegFrame(SOF0, 0, 5)),
      jpegOf(jpegFrame(SOF0, 5, 0)),
      animated,
    ]) {
      expect(readImageHeader(bytes)).toBeNull();
    }
  });

  it('survives every cut and every flipped byte of a real file', () => {
    for (const [name, bytes] of Object.entries(encodedImages)) {
      for (let at = 0; at < bytes.length; at += 1) {
        const cut = readImageHeader(bytes.subarray(0, at));
        if (cut) expect(cut, `${name} cut at ${at}`).toMatchObject(ENCODED_SIZE);
        const flipped = bytes.slice();
        flipped[at] = (flipped[at] as number) ^ 0xff;
        const header = readImageHeader(flipped);
        if (header) expect(Math.min(header.width, header.height)).toBeGreaterThan(0);
      }
      expect(readImageHeader(bytes.subarray(0, 20)), name).toBeNull();
    }
  });
});
