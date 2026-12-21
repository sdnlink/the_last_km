// AM-CONTRACT BVD-01: 运行候选 Web 的既有浏览器测试并保留原始诊断。
// AM-CONTRACT BVD-02: 将本地浏览器加载的脚本映射到仓库路径并保存实测区间。
// AM-CONTRACT BVD-03: 核对候选测试与 Web 构建入口，向控制器输出浏览器采样。
import {spawn} from 'node:child_process';
import {readFile, readdir, realpath, mkdtemp, mkdir, rm} from 'node:fs/promises';
import {resolve, join, sep, basename} from 'node:path';

async function runTests(browser, web, tests, outputDirectory, temporaryDirectory) {
  const setup = join(temporaryDirectory, 'config');
  await mkdir(setup);
  await new Promise((done, reject) => {
    const child = spawn(process.execPath, ['--test', '--test-concurrency=1', '--', ...tests], {
      env: {...process.env, CHROME_BIN: browser, AUTO_MONITOR_WEB_BIN: web,
        AUTO_MONITOR_UI_COVERAGE: outputDirectory, AUTO_MONITOR_UI_SCREENSHOTS: outputDirectory,
        TMPDIR: temporaryDirectory, TMP: temporaryDirectory, TEMP: temporaryDirectory, XDG_CONFIG_HOME: setup},
      stdio: ['ignore', 'pipe', 'inherit'],
    });
    child.stdout.pipe(process.stderr, {end: false});
    child.once('error', reject);
    child.once('close', (code, signal) => {
      if (code === 0) done();
      else reject(new Error(`浏览器测试失败 (${signal ?? code})`));
    });
  });
}

async function collectSamples(outputDirectory) {
  const records = [];
  for (const name of (await readdir(outputDirectory)).sort()) {
    if (!name.endsWith('.json')) continue;
    const samples = JSON.parse(await readFile(join(outputDirectory, name), 'utf8'));
    for (const sample of samples) {
      const url = new URL(sample.url);
      if (url.protocol !== 'http:' || url.hostname !== '127.0.0.1' ||
          !/^\/[a-z0-9][a-z0-9.-]*\.js$/i.test(url.pathname)) continue;
      const file = basename(url.pathname);
      const path = file === 'translations.js' ? 'console/static/translations.js' : `web/${file}`;
      records.push({path, source:sample.source, ranges:sample.functions.flatMap(fn=>fn.ranges)});
    }
  }
  if (!records.length) throw new Error('浏览器测试没有采集到本地 Web 脚本');
  return records;
}

async function main([browser, ...tests]) {
  if (!browser || !process.env.CARGO_TARGET_DIR || !process.env.AUTO_MONITOR_EXECUTION_ROOT || !tests.length) {
    throw new Error('需要浏览器、候选测试、CARGO_TARGET_DIR 和 AUTO_MONITOR_EXECUTION_ROOT');
  }
  const testRoot = await realpath('web/tests');
  const paths = await Promise.all(tests.map(test=>realpath(test)));
  if (paths.some(path=>!path.startsWith(testRoot+sep))) {
    throw new Error('浏览器覆盖测试须位于候选的 web/tests 目录内');
  }
  const web = await realpath(resolve(process.env.CARGO_TARGET_DIR, 'debug',
    process.platform === 'win32' ? 'auto-monitor-web.exe' : 'auto-monitor-web'));
  const outputDirectory = await mkdtemp(join(process.env.AUTO_MONITOR_EXECUTION_ROOT, 'browser-coverage-'));
  // Linux checks share a private /tmp mount. Chrome's SingletonSocket needs a short path.
  const temporaryDirectory = await mkdtemp(process.platform === 'linux' ? '/tmp/am-ui-' : join(outputDirectory, 'tmp-'));
  try {
    await runTests(browser, web, paths, outputDirectory, temporaryDirectory);
    return await collectSamples(outputDirectory);
  } finally {
    await rm(temporaryDirectory, {recursive: true, force: true});
  }
}

try {
  process.stdout.write(JSON.stringify(await main(process.argv.slice(2))));
} catch (error) {
  console.error(error);
  process.exitCode = 1;
}
