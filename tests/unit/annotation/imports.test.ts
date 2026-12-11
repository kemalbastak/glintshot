import { existsSync, readFileSync, readdirSync } from 'node:fs';
import { dirname, join, relative, resolve } from 'node:path';
import { describe, expect, it } from 'vitest';

const root = resolve(import.meta.dirname, '..', '..', '..', 'src', 'annotation');
const specifier =
  /(?:import|export)\s[^'"]*?from\s*['"]([^'"]+)['"]|import\s*\(\s*['"]([^'"]+)['"]\s*\)|import\s+['"]([^'"]+)['"]/g;
const banned = /^(?:vue|pinia|vue-i18n)(?:\/|$)|^@tauri-apps\//;

function specifiers(source: string): string[] {
  return [...source.matchAll(specifier)].map((m) => m[1] ?? m[2] ?? m[3] ?? '');
}

function resolveLocal(from: string, spec: string): string {
  const base = resolve(dirname(from), spec);
  const candidate = [`${base}.ts`, join(base, 'index.ts'), base].find(existsSync);
  if (!candidate) throw new Error(`unresolved ${spec} from ${from}`);
  return candidate;
}

function graph(entry: string): Map<string, string[]> {
  const seen = new Map<string, string[]>();
  const queue = [entry];
  while (queue.length > 0) {
    const file = queue.pop() as string;
    if (seen.has(file)) continue;
    const specs = specifiers(readFileSync(file, 'utf8'));
    seen.set(file, specs);
    for (const spec of specs) if (spec.startsWith('.')) queue.push(resolveLocal(file, spec));
  }
  return seen;
}

function tsFiles(dir: string): string[] {
  return readdirSync(dir, { withFileTypes: true }).flatMap((e) =>
    e.isDirectory()
      ? tsFiles(join(dir, e.name))
      : e.name.endsWith('.ts')
        ? [join(dir, e.name)]
        : [],
  );
}

describe('annotation import graph', () => {
  it('detects banned specifiers in every import form', () => {
    const found = specifiers(
      "import { ref } from 'vue';\nimport type { X } from '@tauri-apps/api/core';\nexport * from './a';\nconst m = import('pinia');\nimport 'vue-i18n';",
    );
    expect(found).toEqual(['vue', '@tauri-apps/api/core', './a', 'pinia', 'vue-i18n']);
    expect(found.filter((s) => banned.test(s))).toHaveLength(4);
    expect(banned.test('vue-konva')).toBe(false);
  });

  it('no-vue-imports', () => {
    const files = graph(join(root, 'index.ts'));
    const offenders = [...files].flatMap(([file, specs]) =>
      specs.filter((s) => banned.test(s)).map((s) => `${relative(root, file)}: ${s}`),
    );
    expect(offenders).toEqual([]);
    const external = new Set([...files.values()].flat().filter((s) => !s.startsWith('.')));
    expect([...external]).toEqual(['konva']);
  });

  it('the barrel reaches every module of the engine', () => {
    const reached = new Set(graph(join(root, 'index.ts')).keys());
    expect(
      tsFiles(root)
        .filter((f) => !reached.has(f))
        .map((f) => relative(root, f)),
    ).toEqual([]);
  });
});
