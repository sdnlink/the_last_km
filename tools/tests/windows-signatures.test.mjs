import test from 'node:test';
import assert from 'node:assert/strict';
import {mkdtemp, mkdir, readFile, rm, writeFile} from 'node:fs/promises';
import {spawnSync} from 'node:child_process';
import {tmpdir} from 'node:os';
import path from 'node:path';
import {fileURLToPath} from 'node:url';

const root = fileURLToPath(new URL('../../', import.meta.url));
const powershell = process.env.AUTO_MONITOR_TEST_PWSH || (process.platform === 'win32' ? 'pwsh' : null);
for (const scenario of ['valid', 'missing', 'empty', 'duplicate', 'invalid', 'no-signer', 'no-timestamp']) {
  test(`Windows signature gate: ${scenario}`, {skip: !powershell}, async t => {
    const work = await mkdtemp(path.join(tmpdir(), 'windows-signature-'));
    t.after(() => rm(work, {recursive: true, force: true}));
    const files = path.join(work, 'files');
    await mkdir(files);
    if (scenario !== 'missing') await writeFile(path.join(files, 'app.exe'), scenario === 'empty' ? '' : 'PE bytes');
    if (scenario === 'duplicate') await writeFile(path.join(files, 'another.exe'), 'extra bytes');
    const script = path.join(work, 'check.ps1');
    await writeFile(script, `
function Get-AuthenticodeSignature {
  param($LiteralPath)
  $certificate=[pscustomobject]@{ Subject='CN=Test Publisher'; Thumbprint='ABC123' }
  return [pscustomobject]@{
    Status=$(if ($env:SIGN_SCENARIO -eq 'invalid') { 'HashMismatch' } else { 'Valid' })
    SignerCertificate=$(if ($env:SIGN_SCENARIO -eq 'no-signer') { $null } else { $certificate })
    TimeStamperCertificate=$(if ($env:SIGN_SCENARIO -eq 'no-timestamp') { $null } else { $certificate })
  }
}
$failure=''
try { & $env:SIGN_CHECK -Directory $env:SIGN_FILES -Extensions '.exe' } catch { $failure=$_.Exception.Message }
@{failure=$failure} | ConvertTo-Json -Compress
`);
    const result = spawnSync(powershell, ['-NoProfile', '-File', script], {
      cwd: work, encoding: 'utf8', timeout: 20000,
      env: {...process.env, SIGN_SCENARIO: scenario, SIGN_FILES: files, SIGN_CHECK: path.join(root, 'tools/verify-windows-signatures.ps1')}
    });
    assert.equal(result.status, 0, result.stderr);
    const value = JSON.parse(result.stdout.trim());
    if (scenario === 'valid') {
      assert.equal(value.failure, '');
      const receipt = JSON.parse((await readFile(path.join(work, 'artifacts/windows-signatures.json'), 'utf8')).replace(/^\uFEFF/, ''));
      assert.equal(receipt.length, 1);
      assert.equal(receipt[0].file, 'app.exe');
      assert.equal(receipt[0].signer, 'CN=Test Publisher');
      assert.match(receipt[0].sha256, /^[A-F0-9]{64}$/);
    } else {
      assert.match(value.failure, ['missing', 'empty', 'duplicate'].includes(scenario) ? /Expected one nonempty/ : /Invalid or untimestamped signature/);
      await assert.rejects(readFile(path.join(work, 'artifacts/windows-signatures.json')), {code: 'ENOENT'});
    }
  });
}
