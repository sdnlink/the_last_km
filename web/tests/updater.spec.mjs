import test from 'node:test';
import assert from 'node:assert/strict';
import {spawn} from 'node:child_process';
import {createInterface} from 'node:readline';
import {mkdtemp, rm} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import path from 'node:path';

const {chromium} = await import(process.env.PLAYWRIGHT_MODULE || 'playwright');

test('desktop shows the new release and opens its verified installer', {timeout: 30000}, async t => {
  const data = await mkdtemp(path.join(tmpdir(), 'desktop-updater-'));
  t.after(() => rm(data, {recursive: true, force: true}));
  const server = spawn(process.env.AUTO_MONITOR_WEB_BIN || path.resolve('target/debug/auto-monitor-web'),
    ['--bind', '127.0.0.1:0', '--data-dir', data], {stdio: ['ignore', 'pipe', 'pipe']});
  t.after(() => {server.kill();});
  const url = await new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(Error('Web server did not start')), 10000);
    createInterface({input: server.stdout}).on('line', line => {
      if (line.startsWith('Listening on ')) {clearTimeout(timer); resolve(line.slice(13));}
    });
    server.on('error', reject);
  });
  const browser = await chromium.launch({executablePath: process.env.CHROME_BIN || '/usr/bin/google-chrome', headless: true, args: ['--no-sandbox']});
  t.after(() => browser.close());
  const page = await browser.newPage();
  await page.addInitScript(() => {
    window.__updaterCalls = [];
    window.__TAURI__ = {
      core: {invoke: async (command, args) => {
        window.__updaterCalls.push({command, args});
        if (command === 'list_tasks') return [];
        if (command === 'check_update') return {version: '99.0.0', tag: 'desktop-v99.0.0', asset: 'AutoMonitor-99.0.0-linux-x64.deb'};
        if (command === 'install_update') return '已打开安装程序';
        return undefined;
      }},
      event: {listen: async () => () => {}},
    };
  });
  await page.goto(url);
  await page.getByRole('button', {name: /发现新版本 99\.0\.0/}).waitFor({timeout: 10000});
  await page.getByRole('button', {name: /发现新版本 99\.0\.0/}).click();
  await page.getByRole('button', {name: '下载并安装'}).click();
  await page.getByRole('status').filter({hasText: '已打开安装程序'}).waitFor();
  const calls = await page.evaluate(() => window.__updaterCalls);
  assert.ok(calls.some(call => call.command === 'install_update' && call.args.tag === 'desktop-v99.0.0'));
});
