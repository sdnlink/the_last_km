import test from 'node:test';
import assert from 'node:assert/strict';
import {mkdtemp, mkdir, symlink, writeFile, rm} from 'node:fs/promises';
import {spawnSync} from 'node:child_process';
import {tmpdir} from 'node:os';
import path from 'node:path';
import {contentCheckCommand} from '../native-upgrade-command.mjs';

const powershell = process.env.AUTO_MONITOR_TEST_PWSH || (process.platform === 'win32' ? 'pwsh' : null);
for (const platform of ['linux', 'win32']) {
  test('upgrade content check executes and propagates failures: ' + platform,
    {skip: platform === 'win32' ? !powershell : process.platform === 'win32'}, async t => {
      const root = await mkdtemp(path.join(tmpdir(), 'upgrade-command-'));
      t.after(() => rm(root, {recursive: true, force: true}));
      await mkdir(path.join(root, 'tests'));
      await writeFile(path.join(root, 'tests/delivery.test.cjs'),
        "require('node:assert/strict').equal(require('node:fs').readFileSync('app.txt','utf8'),'expected');");
      let binary = process.execPath;
      if (process.platform !== 'win32') {
        const directory = path.join(root, "space ' in path");
        await mkdir(directory);
        binary = path.join(directory, 'node');
        await symlink(process.execPath, binary);
      }
      const command = contentCheckCommand(binary, platform);
      const run = () => spawnSync(platform === 'win32' ? powershell : '/bin/sh',
        platform === 'win32' ? ['-NoProfile', '-NonInteractive', '-Command', command] : ['-c', command],
        {cwd: root, encoding: 'utf8', timeout: 20000});
      const missing = run();
      assert.notEqual(missing.status, 0);
      assert.match(missing.stderr, /ENOENT/);
      await writeFile(path.join(root, 'app.txt'), 'expected');
      const passed = run();
      assert.equal(passed.status, 0, passed.stderr);
      await writeFile(path.join(root, 'app.txt'), 'wrong');
      const failed = run();
      assert.notEqual(failed.status, 0);
      assert.match(failed.stderr, /AssertionError/);
      assert.equal(contentCheckCommand(binary), contentCheckCommand(binary, process.platform));
    });
}
