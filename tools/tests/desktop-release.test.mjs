import test from 'node:test';
import assert from 'node:assert/strict';
import {mkdtemp, mkdir, writeFile, readFile, rm} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import path from 'node:path';
import {prepareRelease} from '../prepare-desktop-release.mjs';

async function fixture(t, platform) {
  const root = await mkdtemp(path.join(tmpdir(), 'desktop-release-'));
  t.after(() => rm(root, {recursive: true, force: true}));
  const config = path.join(root, 'crates/auto-monitor-desktop');
  const bundle = path.join(root, 'target/release/bundle', platform === 'win32' ? 'nsis' : platform === 'linux' ? 'deb' : 'dmg');
  await mkdir(config, {recursive: true});
  await mkdir(bundle, {recursive: true});
  await writeFile(path.join(config, 'tauri.conf.json'), JSON.stringify({version: '0.1.1'}));
  return {root, bundle};
}

test('stage the Windows installer and executable with distinct versioned names', async t => {
  const {root, bundle} = await fixture(t, 'win32');
  await writeFile(path.join(bundle, 'Auto Monitor_0.1.1_x64-setup.exe'), 'installer bytes');
  await writeFile(path.join(root, 'target/release/auto-monitor-desktop.exe'), 'executable bytes');
  assert.deepEqual(await prepareRelease(root, 'win32', 'x64'), ['AutoMonitor-0.1.1-windows-x64-setup.exe', 'AutoMonitor-0.1.1-windows-x64.exe']);
  assert.equal(await readFile(path.join(root, 'artifacts/desktop-release/AutoMonitor-0.1.1-windows-x64.exe'), 'utf8'), 'executable bytes');
  await assert.rejects(prepareRelease(root, 'win32', 'x64'), /not empty/);
});

test('stage Windows MSI when the x64 bundle was built', async t => {
  const {root, bundle} = await fixture(t, 'win32');
  await writeFile(path.join(bundle, 'Auto Monitor_0.1.1_x64-setup.exe'), 'NSIS bytes');
  await writeFile(path.join(root, 'target/release/auto-monitor-desktop.exe'), 'EXE bytes');
  await mkdir(path.join(root, 'target/release/bundle/msi'), {recursive: true});
  await writeFile(path.join(root, 'target/release/bundle/msi/Auto Monitor_0.1.1_x64.msi'), 'MSI bytes');
  assert.deepEqual(await prepareRelease(root, 'win32', 'x64'), [
    'AutoMonitor-0.1.1-windows-x64-setup.exe', 'AutoMonitor-0.1.1-windows-x64.exe', 'AutoMonitor-0.1.1-windows-x64.msi'
  ]);
});

test('stage the Linux DEB and executable with versioned names', async t => {
  const {root, bundle} = await fixture(t, 'linux');
  await writeFile(path.join(bundle, 'auto-monitor-desktop_0.1.1_amd64.deb'), 'deb bytes');
  await mkdir(path.join(root, 'target/release'), {recursive: true});
  await writeFile(path.join(root, 'target/release/auto-monitor-desktop'), 'ELF bytes');
  assert.deepEqual(await prepareRelease(root, 'linux', 'x64'), ['AutoMonitor-0.1.1-linux-x64.deb', 'AutoMonitor-0.1.1-linux-x64']);
  assert.equal(await readFile(path.join(root, 'artifacts/desktop-release/AutoMonitor-0.1.1-linux-x64'), 'utf8'), 'ELF bytes');
});

test('stage Linux RPM and AppImage only when actually built', async t => {
  const {root, bundle} = await fixture(t, 'linux');
  await writeFile(path.join(bundle, 'auto-monitor_0.1.1_arm64.deb'), 'deb');
  await mkdir(path.join(root, 'target/release/bundle/rpm'), {recursive: true});
  await writeFile(path.join(root, 'target/release/bundle/rpm/auto-monitor-0.1.1.aarch64.rpm'), 'rpm');
  await mkdir(path.join(root, 'target/release/bundle/appimage'), {recursive: true});
  await writeFile(path.join(root, 'target/release/bundle/appimage/auto-monitor-0.1.1-aarch64.AppImage'), 'AppImage');
  await writeFile(path.join(root, 'target/release/auto-monitor-desktop'), 'ELF');
  assert.deepEqual(await prepareRelease(root, 'linux', 'arm64'), [
    'AutoMonitor-0.1.1-linux-arm64.deb', 'AutoMonitor-0.1.1-linux-arm64', 'AutoMonitor-0.1.1-linux-arm64.rpm', 'AutoMonitor-0.1.1-linux-arm64.AppImage'
  ]);
});

test('stage the macOS application in its DMG with the runner architecture', async t => {
  const {root, bundle} = await fixture(t, 'darwin');
  await writeFile(path.join(bundle, 'Auto Monitor_0.1.1_aarch64.dmg'), 'DMG bytes');
  assert.deepEqual(await prepareRelease(root, 'darwin', 'arm64'), ['AutoMonitor-0.1.1-macos-arm64.dmg']);
});

test('refuse missing, empty or ambiguous installer output', async t => {
  const {root, bundle} = await fixture(t, 'darwin');
  await assert.rejects(prepareRelease(root, 'darwin', 'arm64'), /found 0/);
  await writeFile(path.join(bundle, 'current.dmg'), '');
  await assert.rejects(prepareRelease(root, 'darwin', 'arm64'), /empty executable/);
  await writeFile(path.join(bundle, 'old.dmg'), 'old');
  await assert.rejects(prepareRelease(root, 'darwin', 'arm64'), /found 2/);
});
