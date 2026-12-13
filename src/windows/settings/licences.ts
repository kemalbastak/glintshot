import licencesUrl from '../../assets/third-party-licenses.json?url';
import { asciiLower } from '../../i18n';
import { internalError } from '../../ipc/errors';

export interface LicenceEntry {
  name: string;
  version: string;
  license: string;
  texts: readonly string[];
}

export const PAGE_SIZE = 50;

const isRecord = (value: unknown): value is Record<string, unknown> =>
  typeof value === 'object' && value !== null;

function text(value: unknown): string {
  if (typeof value !== 'string') throw internalError();
  return value;
}

function list(value: unknown): unknown[] {
  if (!Array.isArray(value)) throw internalError();
  return value;
}

export function parseLicences(json: unknown): LicenceEntry[] {
  if (!isRecord(json)) throw internalError();
  const texts = list(json.texts).map(text);
  return list(json.packages).map((entry) => {
    if (!isRecord(entry)) throw internalError();
    return {
      name: text(entry.name),
      version: text(entry.version),
      license: text(entry.license),
      texts: list(entry.texts).map((index) => text(texts[Number(index)])),
    };
  });
}

export async function loadLicences(): Promise<LicenceEntry[]> {
  const response = await fetch(licencesUrl);
  if (!response.ok) throw internalError();
  return parseLicences(await response.json());
}

export function findByName(entries: readonly LicenceEntry[], query: string): LicenceEntry[] {
  const wanted = asciiLower(query.trim());
  return entries.filter(({ name }) => asciiLower(name).includes(wanted));
}
