// Shared renderer: representative long tasks, live results, safe text and existing Git detail entry.
import test from 'node:test';
import assert from 'node:assert/strict';
import {readFile,mkdir,writeFile} from 'node:fs/promises';
import path from 'node:path';
const {chromium}=await import(process.env.PLAYWRIGHT_MODULE||'playwright');
for(const width of [1100,390])test(`delivery overview, filters and retained details at ${width}px`,{timeout:45000},async t=>{
 const browser=await chromium.launch({executablePath:process.env.CHROME_BIN||'/usr/bin/google-chrome',headless:true,args:['--no-sandbox']});t.after(()=>browser.close());
 const page=await browser.newPage({viewport:{width,height:950}});page.setDefaultTimeout(8000);
 await page.route('http://delivery.test/**',async route=>{
  const name=new URL(route.request().url()).pathname;
  await route.fulfill({contentType:name.endsWith('.js')?'text/javascript':name.endsWith('.css')?'text/css':'text/html',body:name==='/'?'<!doctype html><html lang="zh-CN"><head><meta charset="utf-8"><link rel="stylesheet" href="/style.css"></head><body><main data-workspace-pane="delivery" style="grid-row:1/-1;overflow:auto;max-width:960px;width:100%;margin:auto"></main></body></html>':await readFile(name==='/translations.js'?'console/static/translations.js':'web'+name,'utf8')});
 });
 await page.goto('http://delivery.test/');await page.coverage.startJSCoverage({resetOnNavigation:false});
 await page.evaluate(async()=>{
  const {historyPanel}=await import('/history-ui.js');
  const commit='a'.repeat(40),check={check_id:'A-1',status:'passed',command:'实际内容断言',artifacts:['/run/check.log']};
  window.result={task_branch:'auto-monitor/example',source_branch:'main',auto_merge:true,assignments:[
   {id:'T-1',title:'交付完整设计文档，统一目录结构、数据模型、业务流程与分阶段验收内容；长任务说明保留原文并在详情中完整阅读。',outputs:'docs/design.md 与逐条需求验证映射',summary:'完成步数环球设计文档，涵盖路线、旅程、奖励、隐私与后续实施边界。',files:['docs/design.md','docs/models.md','docs/flows.md','docs/acceptance.md'],module_id:'design',repository:'main',status:'available',accepted:true,accepted_at:1797300000,commit,merged:true,delivery_id:'d1',checks:[check,{...check,check_id:'prepare-1',status:'failed',command:'历史准备失败仍保留'}]},
   {id:'T-2',title:'对同一候选进行最终只读验证，确认当前授权需求、关联模块及检查配置均闭环，并形成可交给用户确认的设计交付结论。',outputs:'设计验收报告及原始检查记录',summary:'已独立核对设计内容与证据，设计交付通过；App 实现尚未开始。',kind:'verification',files:['docs/design.md'],module_id:'design',repository:'main',status:'available',accepted:true,accepted_at:1797300300,commit,merged:false,delivery_id:'d2',checks:[check]},
   {id:'T-3',title:'完善实施前业务决定与真实验证提案',outputs:'docs/implementation-decisions.md 与 docs/verification-plan.md',summary:'等待用户决定与 macOS 执行环境',module_id:'app',repository:'main',status:'partial',accepted:false,current:true,checks:[]},
   {id:'T-4',title:'交付可运行的基础旅程',outputs:'工程、地图、步数同步与单元测试',module_id:'app',repository:'main',status:'pending',checks:[]},
   {id:'T-5',title:'独立验证基础旅程',kind:'verification',module_id:'app',repository:'main',status:'pending'},
   {id:'T-6',title:null,module_id:'app',repository:'main',status:'pending'},
   {id:'legacy-1',title:'<img src=x onerror=alert(1)>',repository:'main',status:'historical',commit,delivery_id:'old',checks:[]}
  ]};
  window.fail=false;window.reads=0;window.gitFail=true;window.versionFail=true;window.versionReads=0;
  const transport={async taskOperation(id,action,payload){if(action==='delivery-manifest'){window.versionReads++;if(window.versionFail)throw Error('版本读取失败');return {commit:'a'.repeat(40),records:['完整原始版本记录']};}if(action==='business-progress'){window.reads++;if(window.fail)throw Error('交付读取测试失败');return structuredClone(window.result);}if(action==='git-record'){if(window.gitFail)throw Error('提交详情读取失败');return {repository:'main',source_branch:'main',commit,tree:commit,author:'Test',subject:'交付设计文档',present_in_source:true,files:'docs/design.md',patch:'+设计文档',audit:{status:'not_recorded'}};}throw Error('unexpected operation: '+action);}};
  window.panel=historyPanel({id:'task-1',status:'Paused'},transport);document.querySelector('main').append(window.panel);window.panel.open=true;
 });
 const panel=page.locator('.history-panel'),first=panel.locator('[data-assignment-id="T-1"]');
 const description=first.locator('.delivery-description'),checks=first.locator('.delivery-checks');
 const details=description.locator(':scope>summary');
 await details.waitFor();
 assert.deepEqual(await panel.getByRole('definition').allTextContents(),['7','2','1','3']);
 assert.equal(await panel.locator('.delivery-card').count(),7);
 assert.equal(await panel.locator('.delivery-card img').count(),0);
 assert.equal(await first.getByText('交付结果',{exact:true}).isVisible(),false);
 assert.equal(await first.getByRole('list',{name:'交付产物',exact:true}).count(),0);
 assert.equal(await first.getByRole('button',{name:'查看提交 T-1',exact:true}).count(),0);
 const third=panel.locator('[data-assignment-id="T-3"]');await third.getByText('当前任务',{exact:true}).waitFor();assert.equal(await third.getByText('计划交付',{exact:true}).isVisible(),false);
 assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),true);
 const search=panel.getByRole('searchbox',{name:'搜索交付任务',exact:true}),status=panel.getByLabel('筛选交付状态',{exact:true}),module=panel.getByLabel('筛选业务模块',{exact:true});
 await search.fill('docs/flows.md');assert.equal(await panel.locator('.delivery-card').count(),1);await search.fill('无匹配内容');await panel.getByText('没有匹配的交付任务',{exact:true}).waitFor();await search.fill('');
 for(const [value,count] of [['available',2],['current',1],['partial',1],['pending',3],['',7]]){await status.selectOption(value);assert.equal(await panel.locator('.delivery-card').count(),count);}
 await module.selectOption('design');assert.equal(await panel.locator('.delivery-card').count(),2);
 await search.fill('不匹配');
 for(const [label,value,count] of [['待补验','partial',1],['已交付','available',2],['待交付','pending',3],['全部任务','',7]]){const metric=panel.getByRole('button',{name:label==='全部任务'?'查看全部任务列表':`查看${label}任务列表`,exact:true});await metric.click();assert.equal(await status.inputValue(),value);assert.equal(await module.inputValue(),'');assert.equal(await search.inputValue(),'');assert.equal(await panel.locator('.delivery-card').count(),count);assert.equal(await metric.getAttribute('aria-pressed'),'true');assert.equal(await panel.getByRole('region',{name:'交付任务列表',exact:true}).evaluate(node=>node===document.activeElement),true);}
 assert.equal(await panel.locator('[data-report-kind="delivery-manifest"]').isVisible(),false);assert.equal(await page.evaluate(()=>window.versionReads),0);
 await panel.getByRole('button',{name:'查看版本详情',exact:true}).click();await panel.getByRole('heading',{name:'交付版本详情',exact:true}).waitFor();await panel.getByRole('alert').getByText('版本读取失败',{exact:true}).waitFor();assert.equal(await panel.locator('.delivery-list').isVisible(),false);
 await page.evaluate(()=>window.versionFail=false);await panel.getByRole('button',{name:'刷新交付版本',exact:true}).click();await panel.locator('pre').getByText(/完整原始版本记录/).waitFor();if(process.env.AUTO_MONITOR_UI_SCREENSHOTS)await page.screenshot({path:path.join(process.env.AUTO_MONITOR_UI_SCREENSHOTS,`version-detail-${width}.png`)});await panel.getByRole('button',{name:'返回交付列表',exact:true}).click();assert.equal(await panel.getByRole('button',{name:'查看版本详情',exact:true}).evaluate(node=>node===document.activeElement),true);
 await panel.getByRole('button',{name:'查看审计详情',exact:true}).click();await panel.getByRole('heading',{name:'审计引用详情',exact:true}).waitFor();assert.equal(await panel.getByRole('button',{name:'执行操作',exact:true}).isDisabled(),true);await panel.getByRole('button',{name:'返回交付列表',exact:true}).click();

 await details.click();await checks.locator('summary').click();
 await first.getByText('交付结果',{exact:true}).waitFor();
 await first.getByRole('list',{name:'交付产物',exact:true}).getByText('docs/design.md',{exact:true}).waitFor();
 await description.getByText('docs/acceptance.md',{exact:true}).waitFor();await checks.getByText(/历史准备失败仍保留/).waitFor();
 await panel.getByRole('button',{name:'刷新业务进度',exact:true}).click();assert.equal(await description.evaluate(node=>node.open),true);assert.equal(await checks.evaluate(node=>node.open),true);
 await checks.locator('summary').click();await details.click();
 await page.evaluate(()=>window.fail=true);await panel.getByRole('button',{name:'刷新业务进度',exact:true}).click();await panel.getByRole('alert').getByText('交付读取测试失败',{exact:true}).waitFor();assert.equal(await panel.locator('.delivery-card').count(),7);
 await page.evaluate(()=>window.fail=false);await panel.getByRole('button',{name:'刷新业务进度',exact:true}).click();
 await details.click();await first.getByRole('button',{name:'查看提交 T-1',exact:true}).click();const dialog=page.getByRole('dialog',{name:'Git 交付详情',exact:true});await dialog.getByRole('alert').getByText('提交详情读取失败',{exact:true}).waitFor();await dialog.getByRole('button',{name:'关闭提交详情',exact:true}).click();
 await page.evaluate(()=>window.gitFail=false);await first.getByRole('button',{name:'查看提交 T-1',exact:true}).click();await dialog.getByText('docs/design.md',{exact:true}).waitFor();await dialog.getByRole('button',{name:'关闭提交详情',exact:true}).click();
 if(process.env.AUTO_MONITOR_UI_SCREENSHOTS){await mkdir(process.env.AUTO_MONITOR_UI_SCREENSHOTS,{recursive:true});await panel.locator('.delivery-record-summary').screenshot({path:path.join(process.env.AUTO_MONITOR_UI_SCREENSHOTS,`record-summary-${width}.png`)});await page.evaluate(()=>scrollTo(0,0));await page.screenshot({path:path.join(process.env.AUTO_MONITOR_UI_SCREENSHOTS,`overview-light-${width}.png`)});await page.evaluate(()=>document.documentElement.dataset.theme='dark');await page.screenshot({path:path.join(process.env.AUTO_MONITOR_UI_SCREENSHOTS,`overview-dark-${width}.png`)});}
 await page.evaluate(()=>{window.result.assignments=[];window.result.task_branch=null;});await panel.getByRole('button',{name:'刷新业务进度',exact:true}).click();await panel.getByText('尚未生成派单',{exact:true}).waitFor();
 assert.deepEqual(await panel.getByRole('definition').allTextContents(),['0','0','0','0']);
 if(process.env.AUTO_MONITOR_UI_SCREENSHOTS)await writeFile(path.join(process.env.AUTO_MONITOR_UI_SCREENSHOTS,`overview-coverage-${width}.json`),JSON.stringify(await page.coverage.stopJSCoverage()));
});
