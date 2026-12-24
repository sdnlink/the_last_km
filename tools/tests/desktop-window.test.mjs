import test from 'node:test';
import assert from 'node:assert/strict';
import {mkdtemp, mkdir, readFile, rm, writeFile} from 'node:fs/promises';
import {spawnSync} from 'node:child_process';
import {tmpdir} from 'node:os';
import path from 'node:path';
import {fileURLToPath} from 'node:url';

const root = fileURLToPath(new URL('../../', import.meta.url));
const powershell = process.env.AUTO_MONITOR_TEST_PWSH || (process.platform === 'win32' ? 'pwsh' : null);

for (const scenario of ['empty', 'dynamic', 'exited', 'timeout']) {
  test(`installed Windows window: ${scenario}`, {skip: !powershell}, async t => {
    const work = await mkdtemp(path.join(tmpdir(), 'desktop-window-'));
    t.after(() => rm(work, {recursive: true, force: true}));
    await mkdir(path.join(work, 'artifacts/native-desktop'), {recursive: true});
    const script = path.join(work, 'check.ps1');
    await writeFile(script, `
$global:windowTestClock = [datetime]'2026-01-01'
$global:windowTestStopped = $false
$global:windowTestProcess = [pscustomobject]@{ Id=987; HasExited=$false; MainWindowHandle=[IntPtr]0; MainWindowTitle=''; ExitCode=9 }
$global:windowTestProcess | Add-Member ScriptMethod Refresh {
  $global:windowTestClock = $global:windowTestClock.AddSeconds(41)
  if ($env:WINDOW_SCENARIO -eq 'exited') { $this.HasExited = $true }
  elseif ($env:WINDOW_SCENARIO -ne 'timeout') { $this.MainWindowHandle = [IntPtr]42 }
  if ($env:WINDOW_SCENARIO -eq 'dynamic') { $this.MainWindowTitle = 'task · Auto Monitor' }
}
function Start-Process { param($FilePath,$ArgumentList,[switch]$PassThru) return $global:windowTestProcess }
function Start-Sleep { param($Milliseconds) }
function Get-Date { return $global:windowTestClock }
function Stop-Process { param($Id,[switch]$Force) $global:windowTestStopped = $true }
$failure = ''
try { & $env:WINDOW_CHECK -Binary 'installed.exe' } catch { $failure = $_.Exception.Message }
@{ failure=$failure; stopped=$global:windowTestStopped; remaining=@(Get-ChildItem $env:RUNNER_TEMP -Filter 'auto-monitor-window-*').Count } | ConvertTo-Json -Compress
`);
    const result = spawnSync(powershell, ['-NoProfile', '-File', script], {
      cwd: work, encoding: 'utf8', timeout: 20000,
      env: {...process.env, RUNNER_TEMP: work, WINDOW_SCENARIO: scenario, WINDOW_CHECK: path.join(root, 'tools/verify-windows-window.ps1')}
    });
    assert.equal(result.status, 0, result.stderr);
    const value = JSON.parse(result.stdout.trim());
    assert.equal(value.remaining, 0, 'launch data is cleaned after success or failure');
    assert.equal(value.stopped, scenario !== 'exited');
    if (scenario === 'exited') assert.match(value.failure, /exited before opening a window: 9/);
    else if (scenario === 'timeout') assert.match(value.failure, /window did not appear/);
    else {
      assert.equal(value.failure, '');
      const receipt = JSON.parse((await readFile(path.join(work, 'artifacts/native-desktop/windows-installed-window.json'), 'utf8')).replace(/^\uFEFF/, ''));
      assert.equal(receipt.pid, 987);
      assert.equal(receipt.window, 42);
      assert.equal(receipt.title, scenario === 'empty' ? '' : 'task · Auto Monitor');
    }
  });
}
