// Stage only distributable programs; CI evidence stays in Actions artifacts.
import {copyFile, mkdir, readFile, readdir, stat} from 'node:fs/promises';
import path from 'node:path';
import {fileURLToPath} from 'node:url';

export async function prepareRelease(root, platform = process.platform, arch = process.arch) {
  if (!['win32', 'darwin', 'linux'].includes(platform)) throw Error(`Unsupported installer platform: ${platform}`);
  if (!['x64', 'arm64'].includes(arch)) throw Error(`Unsupported installer architecture: ${arch}`);
  const {version} = JSON.parse(await readFile(path.join(root, 'crates/auto-monitor-desktop/tauri.conf.json'), 'utf8'));
  if (!/^\d+\.\d+\.\d+$/.test(version)) throw Error('Invalid application version');
  const directory = path.join(root, 'target/release/bundle', platform === 'win32' ? 'nsis' : platform === 'darwin' ? 'dmg' : 'deb');
  const candidates = (await readdir(directory)).filter(name => platform === 'win32' ? name.endsWith('-setup.exe') : name.endsWith(platform === 'darwin' ? '.dmg' : '.deb'));
  if (candidates.length !== 1) throw Error(`Expected one current installer in ${directory}, found ${candidates.length}`);
  const prefix = `AutoMonitor-${version}-${platform === 'win32' ? 'windows' : platform === 'darwin' ? 'macos' : 'linux'}-${arch}`;
  const files = [[path.join(directory, candidates[0]), `${prefix}${platform === 'win32' ? '-setup.exe' : platform === 'darwin' ? '.dmg' : '.deb'}`]];
  if (platform === 'win32') files.push([path.join(root, 'target/release/auto-monitor-desktop.exe'), `${prefix}.exe`]);
  if (platform === 'linux') files.push([path.join(root, 'target/release/auto-monitor-desktop'), prefix]);
  for (const [source] of files) {
    const info = await stat(source);
    if (!info.isFile() || info.size === 0) throw Error(`Missing or empty executable: ${source}`);
  }
  const output = path.join(root, 'artifacts/desktop-release');
  await mkdir(output, {recursive: true});
  if ((await readdir(output)).length) throw Error(`Release staging directory is not empty: ${output}`);
  for (const [source, name] of files) await copyFile(source, path.join(output, name));
  return files.map(([, name]) => name);
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  console.log(JSON.stringify(await prepareRelease(path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..'))));
}
