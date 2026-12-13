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

  it('build an overlay that is bare, hidden, on top and out of the taskbar on every system', () => {
    const overlay = builders.find((builder) => builder.includes('overlay/index.html')) ?? '';
    const flags = [...overlay.matchAll(/\.(\w+)\((true|false)\)/g)].map((match) => match[0]);
    expect(flags.sort()).toEqual([
      '.always_on_top(true)',
      '.content_protected(true)',
      '.decorations(false)',
      '.focused(false)',
      '.maximizable(false)',
      '.resizable(false)',
      '.shadow(false)',
      '.skip_taskbar(true)',
      '.transparent(true)',
      '.visible(false)',
      '.visible_on_all_workspaces(true)',
    ]);
  });

  it('show, hide and focus overlays, cards and pins only through the platform module', () => {
    expect(shell).not.toContain('window.hide()');
    expect(shell).toContain('platform::hide_window(window, "hide_overlay")');
    expect(shell).toContain('platform::hide_window(&window, "hide_quick_card")');
    expect(shell).toContain('platform::focus_window(&window, "focus_overlay")');
  });

  it('give a pin all of its flags, its navigation guard and its events', () => {
    const pin = builders.find((builder) => builder.includes('PIN_URL')) ?? '';
    expect(pinFlags).toHaveLength(10);
    expect(pinFlags).toContain('maximizable');
    for (const flag of pinFlags) expect(pin).toContain(`.${flag}(config.${flag})`);
    expect(pin).toContain('.on_navigation(pin_guard)');
    expect(shell).toContain('pin_windows::on_window_event(&app, id, event)');
    expect(read('lib.rs')).toContain('pin_windows::on_menu(app, event.id())');
  });

  it('set the app menu only on the system that shows it outside of the windows', () => {
    const [before = '', ...after] = shell.split('self.app.set_menu(');
    expect(after).toHaveLength(1);
    const guard = 'if !app_menu::is_used_on(current_platform()) {\n            return Ok(());';
    expect(before.slice(before.lastIndexOf('fn rebuild_app_menu'))).toContain(guard);
  });

  it('open the pin menu outside the event callback, only through the platform module', () => {
    expect(shell).toContain('platform::popup_menu(&window, menu)');
    expect(shell + read('pin_windows.rs')).not.toContain('.popup_menu(');
    expect(read('platform/macos.rs')).toContain('schedule_menu(&MENU_OPEN, perform_on_main_loop');
    expect(read('platform/windows.rs')).toContain('perform_on_this_loop(job)');
    expect(read('platform/windows.rs')).toContain('schedule_menu(&MENU_OPEN, schedule');
  });
});
