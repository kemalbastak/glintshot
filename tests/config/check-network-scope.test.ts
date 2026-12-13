// @vitest-environment node
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { ScriptTree } from '../setup/script-tree';

const script = 'check-network-scope.mjs';
const core = 'crates/glintshot-core/src';
const platform = 'crates/glintshot-platform/src';

let tree: ScriptTree;

beforeEach(() => {
  tree = new ScriptTree();
});

afterEach(() => {
  tree.remove();
});

describe('check-network-scope', () => {
  it('accepts the updater files and names that are only text', () => {
    tree.put('src-tauri/src/updater.rs', 'use tauri_plugin_updater::UpdaterExt;\n');
    tree.put('src-tauri/src/updater_transport.rs', 'use reqwest::Client;\n');
    tree.put('src-tauri/tests/updater.rs', 'use std::net::TcpListener;\n');
    tree.put('src-tauri/tests/updater/loopback.rs', 'use std::net::TcpStream;\n');
    tree.put(
      'src-tauri/src/logging.rs',
      'const NOISY: [&str; 2] = ["reqwest", r#"say "hyper_util""#]; // std::net\n',
    );
    tree.put(`${core}/ocr/mod.rs`, 'const FORBIDDEN: &str = "ShotStore";\n/* recents */\n');
    tree.put(`${core}/recents.rs`, 'pub struct ShotStore;\n');
    tree.put(`${platform}/ocr/macos.rs`, 'fn run(_cancelled: bool) {}\n');
    tree.put(`${platform}/ocr/windows.rs`, 'fn stop() { operation.cancel(); }\n');
    expect(tree.run(script)).toEqual({ code: 0, output: 'check-network-scope: ok\n' });
  });

  it.each([
    ['an HTTP crate', 'src-tauri/src/tray.rs', 'use reqwest::Client;', 'reqwest'],
    ['the HTTP crate below it', `${core}/lib.rs`, 'hyper_util::client::run();', 'hyper_util'],
    ['std::net', `${platform}/lib.rs`, 'use std::net::TcpStream;', 'std::net'],
    ['a grouped std import', `${core}/lib.rs`, 'use std::{fs, net::TcpStream};', 'std::net'],
    ['tokio::net', 'src-tauri/src/setup.rs', 'tokio :: net::TcpStream::connect(a);', 'tokio::net'],
    ['the updater', 'src-tauri/src/lib.rs', 'use tauri_plugin_updater::Builder;', 'updater'],
    [
      'a file that only starts like an updater',
      'src-tauri/src/updaters/a.rs',
      'ureq::get(a);',
      'ureq',
    ],
    [
      'the shot store in recognition',
      `${core}/ocr/reader.rs`,
      'use crate::ShotStore;',
      'ShotStore',
    ],
    ['the frame cache in recognition', `${platform}/ocr/mod.rs`, 'a(FrameCache);', 'FrameCache'],
    ['recents in recognition', `${core}/ocr/a.rs`, 'use crate::recents::add;', 'recents'],
    ['cancel of a Vision request', `${platform}/ocr/macos.rs`, 'request.cancel();', 'cancel'],
    ['cancel by message', `${platform}/ocr/macos.rs`, 'msg_send![request, cancel]', 'cancel'],
  ])('refuses %s', (_, path, line, rule) => {
    tree.put(path, `fn before() { log("a \\" b"); }\n${line}\n`);
    const { code, output } = tree.run(script);
    expect(code).toBe(1);
    expect(output).toContain(`${path}:2`);
    expect(output).toContain(rule);
  });

  it('fails when there is nothing to scan', () => {
    expect(tree.run(script)).toMatchObject({ code: 1 });
  });
});
