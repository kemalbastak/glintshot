import { crc32, deflateSync, inflateSync } from 'node:zlib';
import type { FramePixels } from '../../src/annotation';

const SIGNATURE = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];
const GRAY = 0;
const RGB = 2;

function chunk(name: string, body: Uint8Array): Buffer {
  const out = Buffer.alloc(body.length + 12);
  out.writeUInt32BE(body.length, 0);
  out.write(name, 4, 'latin1');
  out.set(body, 8);
  out.writeUInt32BE(crc32(out.subarray(4, body.length + 8)), body.length + 8);
  return out;
}

function predicted(filter: number, left: number, up: number, corner: number): number {
  if (filter === 0) return 0;
  if (filter === 1) return left;
  if (filter === 2) return up;
  if (filter === 3) return (left + up) >> 1;
  const [a, b, c] = [
    Math.abs(up - corner),
    Math.abs(left - corner),
    Math.abs(left + up - 2 * corner),
  ];
  if (a <= b && a <= c) return left;
  return b <= c ? up : corner;
}

export function decodePng(file: Buffer): FramePixels {
  const parts: Buffer[] = [];
  for (let at = SIGNATURE.length; at < file.length; at += file.readUInt32BE(at) + 12) {
    const body = file.subarray(at + 8, at + 8 + file.readUInt32BE(at));
    if (file.toString('latin1', at + 4, at + 8) === 'IDAT') parts.push(body);
  }
  const [width, height] = [file.readUInt32BE(16), file.readUInt32BE(20)];
  const [depth, kind, interlace] = [file[24], file[25], file[28]];
  if (depth !== 8 || interlace !== 0 || (kind !== GRAY && kind !== RGB)) {
    throw new Error(`png with depth ${depth}, colour type ${kind}, interlace ${interlace}`);
  }
  const channels = kind === RGB ? 3 : 1;
  const stride = width * channels;
  const lines = inflateSync(Buffer.concat(parts));
  const raw = new Uint8Array(stride * height);
  const data = new Uint8ClampedArray(width * height * 4).fill(255);
  for (let y = 0; y < height; y += 1) {
    const filter = lines[y * (stride + 1)] as number;
    for (let i = 0; i < stride; i += 1) {
      const at = y * stride + i;
      const left = i >= channels ? (raw[at - channels] as number) : 0;
      const up = y > 0 ? (raw[at - stride] as number) : 0;
      const corner = y > 0 && i >= channels ? (raw[at - stride - channels] as number) : 0;
      raw[at] = (lines[y * (stride + 1) + 1 + i] as number) + predicted(filter, left, up, corner);
    }
  }
  for (let pixel = 0; pixel < width * height; pixel += 1) {
    for (let channel = 0; channel < 3; channel += 1) {
      data[pixel * 4 + channel] = raw[pixel * channels + (kind === RGB ? channel : 0)] as number;
    }
  }
  return { data, width, height };
}

export function encodePng({ data, width, height }: FramePixels): Buffer {
  const header = Buffer.alloc(13);
  header.writeUInt32BE(width, 0);
  header.writeUInt32BE(height, 4);
  header.set([8, RGB, 0, 0, 0], 8);
  const stride = width * 3 + 1;
  const lines = new Uint8Array(stride * height);
  for (let pixel = 0; pixel < width * height; pixel += 1) {
    const at = Math.floor(pixel / width) * stride + 1 + (pixel % width) * 3;
    lines.set(data.subarray(pixel * 4, pixel * 4 + 3), at);
  }
  return Buffer.concat([
    Buffer.from(SIGNATURE),
    chunk('IHDR', header),
    chunk('IDAT', deflateSync(lines, { level: 9 })),
    chunk('IEND', new Uint8Array(0)),
  ]);
}
