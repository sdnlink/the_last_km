// Exercise the shared approval component in Chrome without creating approvals for legacy tasks.
import test from 'node:test';
import assert from 'node:assert/strict';
import {readFile,mkdir,writeFile} from 'node:fs/promises';
import path from 'node:path';
const {chromium}=await import(process.env.PLAYWRIGHT_MODULE||'playwright');
for(const width of [1100,390])test(`approval availability and version-bound confirmation at ${width}px`,async t=>{
 const browser=await chromium.launch({executablePath:process.env.CHROME_BIN||'/usr/bin/google-chrome',headless:true,args:['--no-sandbox']});t.after(()=>browser.close());
 const page=await browser.newPage({viewport:{width,height:844}});
 await page.route('http://approval.test/**',async route=>route.fulfill({contentType:route.request().url().endsWith('.js')?'text/javascript':'text/html',body:route.request().url().endsWith('.js')?await readFile(new URL(route.request().url()).pathname==='/translations.js'?'console/static/translations.js':'web/'+new URL(route.request().url()).pathname.slice(1),'utf8'):'<!doctype html><html lang="zh-CN"><body></body></html>'}));
 await page.goto('http://approval.test/');await page.coverage.startJSCoverage();
 await page.evaluate(async()=>{
  const {planApproval,acceptanceEditor}=await import('/acceptance-ui.js');
  const editorRoot=document.createElement('section');editorRoot.id='test-acceptance-editor';document.body.append(editorRoot);
  window.editor=acceptanceEditor(editorRoot,{commands:()=>[],onChange:()=>{}});
  window.editor.setManualApproval(false);
  window.value=null;window.saved=[];window.fail=false;
  window.panel=planApproval('T',{async taskOperation(id,action,payload){if(action==='plan-approval')return structuredClone(window.value);if(window.fail)throw Error('待确认内容已变化，请刷新后核对当前版本');window.saved.push({id,action,payload});}},async()=>{});
  document.body.append(window.panel);window.panel.update(null);
 });
 const section=page.locator('.plan-approval');await section.locator('summary').click();
 const editor=page.locator('#test-acceptance-editor');
 await editor.getByRole('button',{name:'添加业务模块'}).click();
 assert.equal(await editor.getByLabel('验收后由我签收').isVisible(),false);
 assert.equal(await editor.getByLabel('先确认方案，再逐模块验收').isVisible(),false);
 assert.equal(await page.evaluate(()=>window.editor.input().managed_plan),false);
 await page.evaluate(()=>window.editor.setManualApproval(true));
 assert.equal(await editor.getByLabel('验收后由我签收').isVisible(),true);
 await section.getByText('当前任务通过补充需求确认业务决定，尚无待确认的执行方案。',{exact:true}).waitFor();
 assert.equal(await section.getByRole('button').isVisible(),false);
 await page.evaluate(()=>{window.value={status:'planning'};window.panel.update(window.value);});
 await section.getByText('正在准备开发方案',{exact:true}).waitFor();
 assert.equal(await section.getByRole('button').isVisible(),false);
 await page.evaluate(()=>{window.value={status:'approved',source:'reviewer',revision:'v0',plan:{auto_merge:true,catalog:{modules:[]},manual_module_acceptance:[],tasks:[]}};window.panel.update(window.value);});
 await section.getByText('审核通过版本 v0',{exact:true}).waitFor();
 assert.equal(await section.getByRole('button').isVisible(),false);
 await page.evaluate(()=>{window.value={status:'plan_pending',revision:'v1',plan:{auto_merge:true,catalog:{modules:[]},manual_module_acceptance:[],tasks:[]}};window.panel.update({status:'plan_pending',revision:'v1'});window.fail=true;});
 const approve=section.getByRole('button',{name:'确认方案并继续',exact:true});await approve.waitFor();await approve.click();
 await section.getByRole('status').getByText('待确认内容已变化，请刷新后核对当前版本',{exact:true}).waitFor();
 assert.deepEqual(await page.evaluate(()=>window.saved),[]);
 await page.evaluate(()=>{window.fail=false;window.value.revision='v2';window.panel.update({status:'plan_pending',revision:'v2'});});
 await section.getByText('待确认版本 v2',{exact:true}).waitFor();await approve.click();
 await section.getByRole('status').getByText('确认和续跑请求已保存',{exact:true}).waitFor();
 assert.deepEqual(await page.evaluate(()=>window.saved),[{id:'T',action:'approve-plan',payload:{revision:'v2',resume:true}}]);
 await page.evaluate(async()=>{
  window.value=null;window.panel.update(null);
  const select=document.createElement('select');select.id='language-select';select.innerHTML='<option value="zh-CN">中文</option><option value="en">English</option>';document.body.append(select);
  (await import('/localization.js')).initializeLocalization();
 });
 await section.getByText('当前任务通过补充需求确认业务决定，尚无待确认的执行方案。',{exact:true}).waitFor();
 await page.locator('#language-select').selectOption('en');
 await section.getByText('Submit business decisions through the requirements input. No execution plan is awaiting confirmation.',{exact:true}).waitFor();
 assert.equal(await section.getByRole('button').isVisible(),false);
 await page.locator('#language-select').selectOption('zh-CN');
 await section.getByText('当前任务通过补充需求确认业务决定，尚无待确认的执行方案。',{exact:true}).waitFor();
 if(process.env.AUTO_MONITOR_UI_SCREENSHOTS){await mkdir(process.env.AUTO_MONITOR_UI_SCREENSHOTS,{recursive:true});await writeFile(path.join(process.env.AUTO_MONITOR_UI_SCREENSHOTS,`approval-coverage-${width}.json`),JSON.stringify(await page.coverage.stopJSCoverage()));}
});
