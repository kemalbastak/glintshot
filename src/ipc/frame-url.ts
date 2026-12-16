import { convertFileSrc } from '@tauri-apps/api/core';

function routeId(id: number): string {
  if (!Number.isSafeInteger(id) || id < 0) throw new RangeError(`invalid id ${id}`);
  return String(id);
}

export function schemeBase(): string {
  return convertFileSrc('', 'glintshot').replace(/\/+$/, '');
}

export function frameUrl(captureId: number, monitorId: number): string {
  return `${schemeBase()}/frame/${routeId(captureId)}/${routeId(monitorId)}`;
}

export function shotUrl(shotId: number, thumb: boolean): string {
  const base = `${schemeBase()}/shot/${routeId(shotId)}`;
  return thumb ? `${base}/thumb` : base;
}

export function shotPixelsUrl(shotId: number): string {
  return `${shotUrl(shotId, false)}/pixels`;
}

export function clipImageUrl(id: number): string {
  return `${schemeBase()}/clip/${routeId(id)}/image`;
}

export function clipThumbUrl(id: number): string {
  return `${schemeBase()}/clip/${routeId(id)}/thumb`;
}
