// Run from the repository root with node --experimental-vm-modules.
// Exercise unchanged source modules in Node; this is not browser visual acceptance.
import assert from 'node:assert/strict';
import {readFile, writeFile} from 'node:fs/promises';
import {createHash} from 'node:crypto';
import {Session} from 'node:inspector';
import {resolve, dirname} from 'node:path';
import {pathToFileURL, fileURLToPath} from 'node:url';
import {SourceTextModule, SyntheticModule, createContext} from 'node:vm';

const root = process.cwd();
const out = resolve(root, 'docs/evidence/development-sequence-fixes-2026-12-16');
const files = ['core.js', 'dialogs.js', 'pages/detail.js', 'pages/tasks.js', 'pages/resources.js'];
const sources = {};
const digest = text => createHash('sha256').update(text).digest('hex');
const session = new Session();
session.connect();
const post = (method, params = {}) => new Promise((ok, fail) =>
  session.post(method, params, (error, result) => error ? fail(error) : ok(result)));
await post('Profiler.enable');
await post('Profiler.startPreciseCoverage', {callCount: true, detailed: true});

function environment() {
  const nodes = new Map();
  const select = key => {
    if (!nodes.has(key)) nodes.set(key, {dataset: {section: 'overview'}, innerHTML: '', textContent: ''});
    return nodes.get(key);
  };
  const document = {documentElement: {lang: 'zh-CN'}, body: {dataset: {taskId: '1'}},
    querySelector: select, querySelectorAll: () => []};
  const context = createContext({document, location: new URL('http://localhost/tasks'),
    URL, URLSearchParams, AbortController, setTimeout, clearTimeout, console});
  return {nodes, select, context};
}

async function loader(context, override) {
  const cache = new Map();
  async function load(path) {
    if (cache.has(path)) return cache.get(path);
    if (override && path === resolve(root, 'console/static/core.js')) {
      const module = new SyntheticModule(['api', 'watch'], function () {
        this.setExport('api', override.api);
        this.setExport('watch', override.watch);
      }, {context, identifier: `adapter:${path}`});
      cache.set(path, module);
      return module;
    }
    const source = await readFile(path, 'utf8');
    sources[path] = digest(source);
    const module = new SourceTextModule(source, {context, identifier: pathToFileURL(path).href});
    cache.set(path, module);
    return module;
  }
  async function link(specifier, parent) {
    const path = specifier.startsWith('/') ? resolve(root, 'console/static', specifier.slice(1)) :
      resolve(dirname(fileURLToPath(parent.identifier)), specifier);
    return load(path);
  }
  return async path => {
    const module = await load(path);
    if (module.status === 'unlinked') await module.link(link);
    if (module.status === 'linked') await module.evaluate();
    return module;
  };
}

// Evaluate all five changed modules and their real dependencies to check imports.
const real = await loader(environment().context);
for (const file of files) await real(resolve(root, 'console/static', file));

// Replace only the HTTP and scheduler boundary for deterministic resource samples.
const env = environment();
let callback, next, calls = 0;
const load = await loader(env.context, {
  api: async path => {assert.equal(path, '/api/resources'); calls++; return next;},
  watch: fn => {callback = fn;},
});
const resources = await load(resolve(root, 'console/static/pages/resources.js'));
resources.namespace.mount();
assert.equal(typeof callback, 'function');
next = {resources: {cpu_percent: 25, memory_used: 512, memory_total: 1024,
  cpu_count: 4, load_average: [1, 2, 3]},
  tasks: [{resources: {rss_bytes: 1024, process_count: 2}},
    {resources: {rss_bytes: 2048, process_count: 3}}]};
await callback();
assert.equal(env.select('#chart-cpu-value').textContent, '25.0%');
assert.equal(env.select('#chart-memory-value').textContent, '50.0%');
assert.match(env.select('#resource-sampling').innerHTML, /已采样/);
assert.match(env.select('#resource-details').innerHTML, /<strong>3 KiB<\/strong>/);
assert.match(env.select('#resource-details').innerHTML, /<strong>5<\/strong>/);
assert.match(env.select('#cpu-chart').innerHTML, /M0\.0 117\.5/);
assert.match(env.select('#memory-chart').innerHTML, /M0\.0 80\.0/);
next = {...next, tasks: []};
for (let index = 0; index < 61; index++) await callback();
assert.equal(calls, 62);
assert.equal((env.select('#cpu-chart').innerHTML.match(/(?:M|L)\d+\.\d+ /g) || []).length, 120);
assert.match(env.select('#resource-details').innerHTML, /<strong>0 B<\/strong>/);

const {result} = await post('Profiler.takePreciseCoverage');
await post('Profiler.stopPreciseCoverage');
session.disconnect();
const paths = files.map(file => resolve(root, 'console/static', file));
const raw = result.filter(script => paths.some(path => script.url === pathToFileURL(path).href));
await writeFile(resolve(out, 'frontend-coverage.raw.json'), JSON.stringify(raw, null, 2) + '\n');
const report = {scope: '五个前端源码文件的增改可执行行：四个模块的命名导入和资源页的内存计算；删除行及契约注释不计入。Node实际模块执行，不包含浏览器视觉验收。',
  runtime: process.version, files: {}, measured: 0, hit: 0};
for (const [index, path] of paths.entries()) {
  const text = await readFile(path, 'utf8');
  assert.equal(digest(text), sources[path]);
  const lines = text.split('\n');
  const numbers = files[index] === 'core.js' ? [1, 2] : files[index] === 'dialogs.js' ? [2] :
    files[index] === 'pages/detail.js' ? [3] : files[index] === 'pages/tasks.js' ? [1] :
    [lines.findIndex(line => line.includes('const memory =')) + 1];
  const counts = {};
  for (const number of numbers) {
    const start = lines.slice(0, number - 1).join('\n').length + (number > 1 ? 1 : 0);
    const offset = start + lines[number - 1].search(/\S/);
    counts[number] = Math.max(0, ...raw.filter(script => script.url === pathToFileURL(path).href)
      .flatMap(script => script.functions)
      .map(fn => fn.ranges.filter(range => range.startOffset <= offset && offset < range.endOffset)
        .sort((a, b) => (a.endOffset - a.startOffset) - (b.endOffset - b.startOffset))[0]?.count || 0));
    assert.ok(counts[number] > 0, `${path}:${number} was not executed`);
  }
  report.files[path.slice(root.length + 1)] = {sha256: digest(text), counts};
  report.measured += numbers.length;
  report.hit += Object.values(counts).filter(count => count > 0).length;
}
await writeFile(resolve(out, 'frontend-coverage.json'), JSON.stringify(report, null, 2) + '\n');
console.log(`Module imports and resource samples passed; changed executable lines ${report.hit}/${report.measured}`);
