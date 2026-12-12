import { readFileSync, readdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';
import { commandResultGuards } from '../../src/ipc/guards';

const tauriDir = resolve(import.meta.dirname, '..', '..', 'src-tauri');
const commandDir = resolve(tauriDir, 'src/commands');

interface CommandFn {
  name: string;
  isAsync: boolean;
  params: string;
  returns: string;
}

const sources = readdirSync(commandDir)
  .filter((file) => file.endsWith('.rs'))
  .map((file) => readFileSync(resolve(commandDir, file), 'utf8'));

const commands: CommandFn[] = sources.flatMap((source) =>
  [
    ...source.matchAll(
      /#\[tauri::command\]\s*pub\s+(async\s+)?fn\s+(\w+)(?:<[^>]*>)?\(([\s\S]*?)\)\s*->\s*([^{]+)\{/g,
    ),
  ].map((match) => ({
    isAsync: match[1] !== undefined,
    name: match[2] ?? '',
    params: match[3] ?? '',
    returns: (match[4] ?? '').trim(),
  })),
);

const buildCommands = [
  ...readFileSync(resolve(tauriDir, 'build.rs'), 'utf8').matchAll(/"([a-z_]+)"/g),
].map((match) => match[1] ?? '');

function params(command: CommandFn): Array<[string, string]> {
  return command.params
    .split(/,(?![^<]*>)/)
    .map((param) => param.trim())
    .filter((param) => param !== '')
    .map((param) => {
      const [name = '', ...type] = param.split(':');
      return [name.trim(), type.join(':').trim()];
    });
}

describe('src-tauri commands', () => {
  it('declares the commands of the build manifest, all async and typed', () => {
    expect(commands.map((c) => c.name).sort()).toEqual([...buildCommands].sort());
    expect(commands.map((c) => c.name).sort()).toEqual(Object.keys(commandResultGuards).sort());
    for (const command of commands) {
      expect(command.isAsync, command.name).toBe(true);
      expect(command.returns, command.name).toMatch(/^CommandResult<.+>$/);
    }
  });

  it('registers every command in the invoke handler', () => {
    const mod = readFileSync(resolve(commandDir, 'mod.rs'), 'utf8');
    const handler = mod.slice(mod.indexOf('generate_handler!['));
    for (const name of buildCommands) expect(handler).toContain(`::${name},`);
  });

  it('takes no bytes, paths or base64 strings through JSON', () => {
    for (const command of commands) {
      for (const [name, type] of params(command)) {
        expect(type, `${command.name}(${name})`).not.toMatch(/Vec<u8>|\bPath(Buf)?\b|&\[u8\]/);
        expect(name, command.name).not.toMatch(/path|base64|bytes|data|rgba/i);
        if (/\bString\b|&str/.test(type)) {
          expect(`${command.name}(${name})`).toBe('report_frontend_error(code)');
        }
      }
    }
  });

  it('reads the caller from the webview window and a raw body only in the two export commands', () => {
    const rawBody = ['overlay_finish', 'editor_export'];
    for (const command of commands) {
      const [first] = params(command);
      expect(first, command.name).toEqual(['window', 'WebviewWindow<R>']);
      const raw = params(command).some(([, type]) => type.startsWith('Request<'));
      expect(raw, command.name).toBe(rawBody.includes(command.name));
    }
    expect(commands.map((c) => c.name)).toEqual(expect.arrayContaining(rawBody));
  });
});
