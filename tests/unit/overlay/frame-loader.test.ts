import { afterEach, describe, expect, it, vi } from 'vitest';
import { loadFrame } from '../../../src/windows/overlay/frame-loader';

const url = 'glintshot://localhost/frame/3/1';
const rgba = Uint8Array.from({ length: 2 * 3 * 4 }, (_, i) => i);

function bitmap(width: number, height: number) {
  return { width, height, close: vi.fn() };
}

function stub(response: Response, decoded = bitmap(2, 3)) {
  const fetchFrame = vi.fn().mockResolvedValue(response);
  const decode = vi.fn().mockResolvedValue(decoded);
  vi.stubGlobal('fetch', fetchFrame);
  vi.stubGlobal('createImageBitmap', decode);
  return { fetchFrame, decode, decoded };
}

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe('loadFrame', () => {
  it('turns raw rgba8 bytes into a bitmap and its pixels, and releases the bitmap', async () => {
    const { fetchFrame, decode, decoded } = stub(new Response(rgba));
    const frame = await loadFrame(url, { width: 2, height: 3, encoding: 'rgba8' });
    expect(fetchFrame.mock.calls[0]?.[0]).toBe(url);
    const image = decode.mock.calls[0]?.[0] as ImageData;
    expect([image.width, image.height]).toEqual([2, 3]);
    expect(frame.source).toBe(decoded);
    expect(frame.pixels).toMatchObject({ width: 2, height: 3 });
    expect([...frame.pixels.data]).toEqual([...rgba]);
    frame.release();
    expect(decoded.close).toHaveBeenCalledTimes(1);
  });

  it('decodes png frames and reads their pixels back from a canvas', async () => {
    const { decoded } = stub(new Response(new Uint8Array([137, 80, 78, 71])));
    const drawImage = vi.fn();
    const getImageData = vi.fn(() => ({ data: new Uint8ClampedArray(rgba), width: 2, height: 3 }));
    vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue({
      drawImage,
      getImageData,
    } as never);
    const frame = await loadFrame(url, { width: 2, height: 3, encoding: 'png' });
    expect(drawImage).toHaveBeenCalledWith(decoded, 0, 0);
    expect([...frame.pixels.data]).toEqual([...rgba]);
    expect(frame.source).toBe(decoded);
  });

  it.each([
    ['a missing frame', new Response(null, { status: 404 }), 'rgba8' as const, 'not-found'],
    ['a consumed frame', new Response(null, { status: 410 }), 'rgba8' as const, 'not-found'],
    ['a server failure', new Response(null, { status: 500 }), 'rgba8' as const, 'internal'],
    ['a short body', new Response(rgba.slice(4)), 'rgba8' as const, 'internal'],
  ])('rejects %s with a typed error', async (_name, response, encoding, code) => {
    const { decode } = stub(response);
    await expect(loadFrame(url, { width: 2, height: 3, encoding })).rejects.toMatchObject({ code });
    expect(decode).not.toHaveBeenCalled();
  });

  it('rejects and closes a png whose size differs from the announced frame', async () => {
    const { decoded } = stub(new Response(new Uint8Array([1])), bitmap(4, 3));
    await expect(loadFrame(url, { width: 2, height: 3, encoding: 'png' })).rejects.toMatchObject({
      code: 'internal',
    });
    expect(decoded.close).toHaveBeenCalledTimes(1);
  });
});
