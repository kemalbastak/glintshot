import { clearMocks, mockConvertFileSrc } from '@tauri-apps/api/mocks';
import { afterEach, describe, expect, it } from 'vitest';
import {
  clipImageUrl,
  clipThumbUrl,
  frameUrl,
  schemeBase,
  shotPixelsUrl,
  shotUrl,
} from '../../../src/ipc/frame-url';

describe('urls of the app scheme', () => {
  afterEach(() => {
    clearMocks();
  });

  it.each([
    ['macos', 'glintshot://localhost'],
    ['windows', 'http://glintshot.localhost'],
  ])('use the origin that the webview of %s serves', (system, origin) => {
    mockConvertFileSrc(system);
    expect(schemeBase()).toBe(origin);
    expect(frameUrl(4, 1)).toBe(`${origin}/frame/4/1`);
    expect(shotUrl(7, false)).toBe(`${origin}/shot/7`);
    expect(shotUrl(7, true)).toBe(`${origin}/shot/7/thumb`);
    expect(shotPixelsUrl(7)).toBe(`${origin}/shot/7/pixels`);
    expect(clipThumbUrl(9)).toBe(`${origin}/clip/9/thumb`);
    expect(clipImageUrl(9)).toBe(`${origin}/clip/9/image`);
  });

  it.each([-1, 1.5, Number.NaN, Number.MAX_SAFE_INTEGER + 1])('refuse the id %d', (id) => {
    mockConvertFileSrc('windows');
    for (const url of [
      () => frameUrl(id, 1),
      () => frameUrl(1, id),
      () => shotUrl(id, true),
      () => shotPixelsUrl(id),
      () => clipThumbUrl(id),
    ]) {
      expect(url).toThrow(RangeError);
    }
  });
});
