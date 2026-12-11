import { clearMocks, mockConvertFileSrc } from '@tauri-apps/api/mocks';
import { afterEach, describe, expect, it } from 'vitest';
import { frameUrl, schemeBase, shotUrl } from '../../../src/ipc/frame-url';

afterEach(() => {
  clearMocks();
});

describe('frame-url', () => {
  it('frame-url-macos-windows', () => {
    mockConvertFileSrc('macos');
    expect(schemeBase()).toBe('glintshot://localhost');
    expect(frameUrl(7, 2)).toBe('glintshot://localhost/frame/7/2');
    mockConvertFileSrc('windows');
    expect(schemeBase()).toBe('http://glintshot.localhost');
    expect(frameUrl(7, 2)).toBe('http://glintshot.localhost/frame/7/2');
  });

  it('builds shot and thumbnail urls', () => {
    mockConvertFileSrc('macos');
    expect(shotUrl(42, false)).toBe('glintshot://localhost/shot/42');
    expect(shotUrl(42, true)).toBe('glintshot://localhost/shot/42/thumb');
  });

  it.each([-1, 1.5, Number.NaN, Number.MAX_SAFE_INTEGER + 1])(
    'rejects id %s that the protocol would not route',
    (id) => {
      mockConvertFileSrc('macos');
      expect(() => frameUrl(id, 0)).toThrow(RangeError);
      expect(() => frameUrl(0, id)).toThrow(RangeError);
      expect(() => shotUrl(id, true)).toThrow(RangeError);
    },
  );
});
