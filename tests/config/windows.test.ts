import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';

const sources = resolve(import.meta.dirname, '..', '..', 'src-tauri', 'src');
const read = (file: string): string => readFileSync(resolve(sources, file), 'utf8');

const [shell = ''] = read('window_manager.rs').split('#[cfg(test)]\nmod tests');
const builders = shell
  .split('WebviewWindowBuilder::new(')
  .slice(1)
  .map((rest) => rest.slice(0, rest.indexOf('.build()')));
const pinFlags = [
  ...(/pub struct PinWindowConfig \{([^}]*)\}/.exec(read('pin_windows.rs'))?.[1] ?? '').matchAll(
    /pub (\w+): bool/g,
  ),
].map((match) => match[1] ?? '');

describe('window builders', () => {
  it('keep every window out of captures', () => {
    expect(builders).toHaveLength(5);
    for (const builder of builders) expect(builder).toContain('.content_protected(');
  });

  it('give a pin all of its flags, its navigation guard and its events', () => {
    const pin = builders.find((builder) => builder.includes('PIN_URL')) ?? '';
    expect(pinFlags).toHaveLength(9);
    for (const flag of pinFlags) expect(pin).toContain(`.${flag}(config.${flag})`);
    expect(pin).toContain('.on_navigation(pin_guard)');
    expect(shell).toContain('pin_windows::on_window_event(&app, id, event)');
    expect(read('lib.rs')).toContain('pin_windows::on_menu(app, event.id())');
  });

  it('open the pin menu outside the event callback, only through the platform module', () => {
    expect(shell).toContain('platform::popup_menu(&window, menu)');
    expect(shell + read('pin_windows.rs')).not.toContain('.popup_menu(');
    expect(read('platform/macos.rs')).toContain('schedule_menu(&MENU_OPEN, perform_on_main_loop');
  });
});
