import test from 'node:test';
import assert from 'node:assert/strict';
import {readFile,mkdir,writeFile} from 'node:fs/promises';
const {chromium}=await import(process.env.PLAYWRIGHT_MODULE||'playwright');
test('assignment records preserve requirements, review results, refresh errors and safe text',{timeout:30000},async t=>{
 const browser=await chromium.launch({executablePath:process.env.CHROME_BIN||'/usr/bin/google-chrome',headless:true,args:['--no-sandbox']});t.after(()=>browser.close());
 const page=await browser.newPage({viewport:{width:390,height:800}});
 await page.route('http://records.test/**',async route=>route.fulfill({contentType:route.request().url().endsWith('.js')?'text/javascript':'text/html',body:route.request().url().endsWith('.js')?await readFile('web/history-ui.js','utf8'):'<!doctype html><html lang="zh-CN"><body></body></html>'}));
 await page.goto('http://records.test/');await page.coverage.startJSCoverage();
 await page.evaluate(async()=>{
  const {assignmentRecords}=await import('/history-ui.js');
  window.state={checkpoint:{tasks:[],accepted:[],receipts:{}}};window.fail=false;window.calls=0;
  const transport={async taskOperation(id,action){if(id!=='T'||action!=='detail')throw Error('unexpected operation');window.calls++;if(window.fail)throw Error('读取失败，请重试');return structuredClone(window.state);}};
  window.panel=assignmentRecords({id:'T',workflow:{calls:0}},transport);document.body.append(window.panel);
 });
 await page.getByRole('status').getByText('尚未生成派单，当前仍在规划需求',{exact:true}).waitFor();
 await page.evaluate(()=>{
  window.state.checkpoint={tasks:[{id:'A',depends_on:[],objective:'<img src=x onerror=alert(1)>',outputs:'输出已保存'},{id:'B',depends_on:['A'],objective:'独立验收',verification:['Given 完成实现 | When 验证 | Then 通过']},{id:'C'}],accepted:['A'],receipts:{A:{summary:'Worker 已保存结果'},'/review/A':{summary:'原证据通过',requests:['补充异常说明']}}};
  window.panel.update({workflow:{calls:1}});
 });
 const rows=page.getByRole('list',{name:'派单与审查记录',exact:true});
 await rows.getByText('输出已保存',{exact:true}).waitFor();await rows.getByText('补充异常说明',{exact:true}).waitFor();
 await rows.getByText('未记录验收标准',{exact:true}).waitFor();assert.equal(await rows.locator('img').count(),0);
 assert.equal(await rows.locator('[aria-current="step"]').getAttribute('data-assignment-id'),'B');
 await page.evaluate(()=>{window.fail=true;});await page.getByRole('button',{name:'刷新派单记录',exact:true}).click();
 await page.getByRole('status').getByText('读取失败，请重试',{exact:true}).waitFor();await rows.getByText('原证据通过',{exact:true}).waitFor();
 await page.evaluate(()=>{
  window.fail=false;window.state.checkpoint.receipts['/contract/spec']={requirements:[{id:'R1',criterion_id:'main:1',requirement:'刷新后保留进度',acceptance:'重开仍显示已接收'}]};
  window.state.checkpoint.receipts['/recovery/referee']={task_id:'B',summary:'由原 Worker 补齐检查证据',requests:['保留候选，补齐原始退出状态']};
  window.state.checkpoint.tasks[0].criterion_ids=['main:1'];delete window.state.checkpoint.receipts['/review/A'];
 });
 await page.getByRole('button',{name:'刷新派单记录',exact:true}).click();
 await rows.getByText('R1 · 刷新后保留进度',{exact:true}).waitFor();await rows.getByText('重开仍显示已接收',{exact:true}).waitFor();await rows.getByText('已接收，未保存审查摘要',{exact:true}).waitFor();
 await rows.locator('[data-assignment-id="B"]').getByText('由原 Worker 补齐检查证据',{exact:true}).waitFor();
 await rows.locator('[data-assignment-id="B"]').getByText('保留候选，补齐原始退出状态',{exact:true}).waitFor();
 assert.equal(await rows.locator('[data-assignment-id="A"]').getByText('Referee 结论',{exact:true}).count(),0);
 await page.locator('summary').click();const before=await page.evaluate(()=>window.calls);
 await page.evaluate(()=>window.panel.update({workflow:{calls:2}}));assert.equal(await page.evaluate(()=>window.calls),before);
 await page.locator('summary').click();await page.getByRole('status').getByText('共 3 条派单',{exact:true}).waitFor();
 const coverage=await page.coverage.stopJSCoverage();await mkdir('/tmp/am-assignment-coverage',{recursive:true});await writeFile('/tmp/am-assignment-coverage/component.json',JSON.stringify(coverage));
});
