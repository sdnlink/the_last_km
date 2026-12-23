async function taskMenu(page,name){
 await page.locator('.task-button[aria-pressed="true"]').click({button:'right'});
 if(name==='删除任务')page.once('dialog',dialog=>dialog.accept());
 await page.getByRole('menu',{name:'任务操作',exact:true}).getByRole('menuitem',{name,exact:true}).click();
}
// Real Chrome/HTTP, local command and role processes, persisted reports and Git.
import test from 'node:test';import assert from 'node:assert/strict';
import {spawn,execFileSync} from 'node:child_process';import {createInterface} from 'node:readline';
import {mkdtemp,mkdir,writeFile,readFile,rm,chmod,readdir} from 'node:fs/promises';import {tmpdir} from 'node:os';import path from 'node:path';
const {chromium}=await import(process.env.PLAYWRIGHT_MODULE||'playwright');
import {openTaskSetting} from './form-options.mjs';
async function wait(file,predicate){let value;const until=Date.now()+20000;while(Date.now()<until){try{value=JSON.parse(await readFile(file,'utf8'));if(predicate(value))return value;}catch(e){if(e.code!=='ENOENT')throw e;}await new Promise(r=>setTimeout(r,50));}throw new Error(JSON.stringify(value));}
for(const width of [1100,390])test(`archive, restore logs and correct a captured report at ${width}px`,{timeout:120000},async(t)=>{
 const root=await mkdtemp(path.join(tmpdir(),'native-management-')),project=path.join(root,'project'),state=path.join(root,'state');await mkdir(project);const git=(...args)=>execFileSync('git',['-C',project,...args],{encoding:'utf8'});git('init','-b','main');git('config','user.name','任务管理验收');git('config','user.email','test@localhost');await writeFile(path.join(project,'README.md'),'initial');git('add','.');git('commit','-m','初始化任务管理验收项目');
 const server=spawn(process.env.AUTO_MONITOR_WEB_BIN||path.resolve('target/debug/auto-monitor-web'),['--bind','127.0.0.1:0','--data-dir',state],{stdio:['ignore','pipe','pipe']});let errors='';server.stderr.on('data',v=>errors+=v);t.after(async()=>{if(server.exitCode===null){const ended=new Promise(r=>server.once('exit',r));server.kill();await ended;}await rm(root,{recursive:true,force:true});});
 const url=await new Promise((resolve,reject)=>{const timer=setTimeout(()=>reject(new Error(errors)),15000);createInterface({input:server.stdout}).on('line',line=>{if(line.startsWith('Listening on ')){clearTimeout(timer);resolve(line.slice(13));}});server.on('error',reject);});const api=(route,payload)=>fetch(url+route,{method:'POST',headers:{'content-type':'application/json',origin:new URL(url).origin},body:JSON.stringify(payload)});
 let response=await api('/api/tasks',{name:'可恢复命令',modules:[{name:'原始日志',program:process.execPath,cwd:project,args:['-e',"console.log('archived original log')"]}]});assert.equal(response.status,201,await response.text());
 const browser=await chromium.launch({executablePath:process.env.CHROME_BIN||'/usr/bin/google-chrome',headless:true,args:['--no-sandbox']});t.after(async()=>{if(process.env.AUTO_MONITOR_UI_COVERAGE){await mkdir(process.env.AUTO_MONITOR_UI_COVERAGE,{recursive:true});await writeFile(path.join(process.env.AUTO_MONITOR_UI_COVERAGE,`management-${width}.json`),JSON.stringify(await page.coverage.stopJSCoverage()));}await browser.close();});const page=await browser.newPage({viewport:{width,height:900}}),pageErrors=[];page.on('pageerror',e=>pageErrors.push(String(e)));t.after(async()=>{if(process.env.AUTO_MONITOR_UI_SCREENSHOTS&&!page.isClosed())await page.screenshot({path:path.join(process.env.AUTO_MONITOR_UI_SCREENSHOTS,'final-'+width+'.png')}).catch(()=>{});});
 if(process.env.AUTO_MONITOR_UI_COVERAGE)await page.coverage.startJSCoverage({resetOnNavigation:false});await page.goto(url);await page.getByRole('button',{name:'运行任务',exact:true}).click();await wait(path.join(state,'native-tasks/task-1.json'),r=>r.task.status==='Succeeded');await taskMenu(page,'归档任务');await page.locator('.archive-row').getByRole('button',{name:'可恢复命令',exact:true}).waitFor();assert.equal((await fetch(url+'/api/tasks').then(r=>r.json())).length,0);
 await page.locator('.archive-row').getByRole('button',{name:'可恢复命令',exact:true}).click();await page.getByRole('button',{name:'读取归档日志',exact:true}).click();await page.locator('.archive-page .log-output').getByText('archived original log',{exact:true}).waitFor();await page.getByText('检查点与交付证据',{exact:true}).click();await page.locator('.archive-page .workflow-detail').getByText(/"attempts"/).waitFor();
 if(process.env.AUTO_MONITOR_UI_COVERAGE){await mkdir(process.env.AUTO_MONITOR_UI_COVERAGE,{recursive:true});await writeFile(path.join(process.env.AUTO_MONITOR_UI_COVERAGE,`management-before-reload-${width}-${Date.now()}.json`),JSON.stringify(await page.coverage.stopJSCoverage()));}await page.reload();if(process.env.AUTO_MONITOR_UI_COVERAGE)await page.coverage.startJSCoverage({resetOnNavigation:false});await page.getByRole('button',{name:'查看归档',exact:true}).click();await page.locator('.archive-row').getByRole('button',{name:'恢复任务',exact:true}).click();await page.getByRole('region',{name:'可恢复命令',exact:true}).waitFor();assert.equal(JSON.parse(await readFile(path.join(state,'native-tasks/task-1.json'),'utf8')).attempts['module-1'],1);
 await page.locator('#task-search').fill('task-1');
 await taskMenu(page,'删除任务');await page.getByRole('heading',{name:'开始一个任务',exact:true}).waitFor();assert.equal((await fetch(url+'/api/tasks').then(r=>r.json())).length,0);
 await page.getByRole('status').getByText('没有匹配的任务',{exact:true}).waitFor();
 await page.locator('#task-search').clear();
 for(const relative of ['native-logs/task-1','native-tasks/task-1.json','native-archive/task-1.json'])await assert.rejects(readFile(path.join(state,relative)),{code:'ENOENT'});
 if(process.env.AUTO_MONITOR_UI_SCREENSHOTS){await mkdir(process.env.AUTO_MONITOR_UI_SCREENSHOTS,{recursive:true});await page.screenshot({path:path.join(process.env.AUTO_MONITOR_UI_SCREENSHOTS,`deleted-${width}.png`)});}
 const adapter=path.join(root,'role.cjs');await writeFile(adapter,`#!${process.execPath}
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict'),args=process.argv.slice(2),text=fs.readFileSync(0,'utf8');const context=JSON.parse(fs.readFileSync(path.join(path.dirname(args[args.indexOf('-o')+1]),'context.json'),'utf8'));let result=context.report_template;
if(context.input_analysis?.diagnosis){const d=JSON.parse(fs.readFileSync(context.evidence_index.file,'utf8')).input_analysis.diagnosis;assert.equal(context.read_only,!context.chat_execution);assert.equal(d.report_draft.report.version,0);result.action='dispatch';if(!d.conversation){assert.equal(context.agent.role,'Referee');result.diagnosis={recovery_options:{version:1,options:[{id:'environment',label:'配置执行环境',category:'environment',owner:'用户',stage:'环境准备',instructions:'按需求准备执行器',verification:'同候选检查回执',resume_condition:'环境准备完成',action:'open_execution_settings'}]}};}if(d.conversation?.question==='模拟上下文超限'){console.error('input_too_large');process.exit(1);}if(d.conversation){assert.equal(d.conversation.question.includes('追问')?d.conversation.messages.length>=1:true,true);if(d.conversation.question.includes('慢速')){console.log(JSON.stringify({type:'item.updated',item:{id:'reply',type:'agent_message',text:'正在核对原始记录'}}));Atomics.wait(new Int32Array(new SharedArrayBuffer(4)),0,0,2500);console.log(JSON.stringify({type:'item.updated',item:{id:'reply',type:'agent_message',text:'核对原始记录完成'}}));Atomics.wait(new Int32Array(new SharedArrayBuffer(4)),0,0,1000);}}if(d.conversation?.question==='完整正文验证'){fs.writeSync(1,JSON.stringify({type:'item.completed',item:{id:'full',type:'agent_message',text:'完整正文开始 '+('Task<Void, Never> 与中文换行内容 '.repeat(500))+' 完整正文结束'}})+'\\n');}if(d.conversation?.question==='模拟报告绑定不匹配')result.task_id='OTHER';if(d.conversation?.question==='模拟报告格式错误')result.version=0;result.summary=d.conversation?'对话回复 '+d.conversation.question:'报告版本与当前模板不符';result.requests=['核对本轮模板，将报告 version 从 0 改为 1','保留 input_revision，再保存并续审'];result.evidence=['当前报告与模板'];fs.writeFileSync(args[args.indexOf('-o')+1],JSON.stringify(result));process.exit(0);}
if(context.repair_only){result=context.invalid_report;result.version=0;fs.writeFileSync(args[args.indexOf('-o')+1],JSON.stringify(result));process.exit(0);}
const contract=(id,verify)=>({id,module_id:'main',file:'app.txt',symbol:'deliver',objective:'交付并核对实际内容',inputs:'原始需求',outputs:'app.txt',boundaries:['仅 app.txt'],verification:['Given 需求 | When 读取 | Then 内容为 delivered'],depends_on:verify?['BUILD']:[],delivery_scope:verify?'requirement':'function',criterion_ids:verify?['main:1','req:1:1']:['main:1'],check_ids:['check:1'],test_files:[],edit_files:verify?[]:['app.txt'],dispatch_requirements:verify?null:{workspace:'project_worktree',tests:[]},publication_check_ids:[],review_test:null,...(verify?{kind:'verification',publication_source_task:null}:{})});
if(context.stage==='plan')result.plan=[contract('BUILD',false),contract('VERIFY',true)];if(context.stage==='coverage')result.action='accept';
if(context.stage==='execute'){if(context.task.id==='BUILD')fs.writeFileSync(path.join(context.workspace,'app.txt'),'delivered');assert.equal(fs.readFileSync(path.join(context.workspace,'app.txt'),'utf8'),'delivered');const log=path.join(context.execution_root,'actual.log');fs.writeFileSync(log,'content assertion passed');result.execution_results=[{check_id:'check:1',command:'Node content assertion',status:'passed',exit_code:0,stdout:log,stderr:'',artifacts:[log]}];result.evidence=[log];}
if(context.stage==='review'){assert.equal(fs.readFileSync(path.join(context.workspace,'app.txt'),'utf8'),'delivered');result.evidence=context.receipts[context.task.id].evidence;if(context.task.id==='BUILD')result.version=0;}
fs.writeFileSync(args[args.indexOf('-o')+1],JSON.stringify(result));
`);await chmod(adapter,0o755);
 const role={program:adapter,provider:'codex'};response=await api('/api/tasks',{name:'修正候选报告',agent:{task_type:'documentation',cwd:project,requirement:'交付 app.txt 并保留原始报告',worker:role,reviewer:role,referee:role,auto_merge:true,checks:{'check:1':'Node content assertion'}}});assert.equal(response.status,201,await response.text());if(process.env.AUTO_MONITOR_UI_COVERAGE){await mkdir(process.env.AUTO_MONITOR_UI_COVERAGE,{recursive:true});await writeFile(path.join(process.env.AUTO_MONITOR_UI_COVERAGE,`management-before-reload-${width}-${Date.now()}.json`),JSON.stringify(await page.coverage.stopJSCoverage()));}await page.reload();if(process.env.AUTO_MONITOR_UI_COVERAGE)await page.coverage.startJSCoverage({resetOnNavigation:false});await page.locator('.task-button').filter({hasText:'修正候选报告'}).click();
 await openTaskSetting(page,'监控与恢复');
 const monitor=page.getByRole('region',{name:'监控与恢复',exact:true});
 const preference=monitor.getByRole('checkbox',{name:'任务失败时自动生成 AI 建议',exact:true});
 await preference.waitFor();assert.equal(await preference.isChecked(),false);
 if(width===1100)await preference.check();
 await page.getByRole('button',{name:'运行任务',exact:true}).click();const taskFile=path.join(state,'native-tasks/task-2.json'),run=path.join(state,'native-runs/task-2'),workflow=path.join(run,'workflow.json');await wait(taskFile,r=>r.task.status==='Failed');const before=JSON.parse(await readFile(workflow,'utf8'));assert.equal(before.calls,6);assert.equal(before.deliveries.filter(r=>r.kind==='candidate').length,1);
 await openTaskSetting(page,'监控与恢复');
 await monitor.getByRole('heading',{name:'当前异常',exact:true}).waitFor();
 if(width===390)await monitor.getByRole('button',{name:'生成 AI 建议',exact:true}).click();
 try {await monitor.getByText('报告版本与当前模板不符',{exact:true}).waitFor({timeout:25000});}
 catch(error){
  const diagnostic=await api('/api/tasks/task-2/monitor-diagnosis',{}).then(response=>response.text());
  throw new Error(diagnostic,{cause:error});
 }
 await monitor.getByText('核对本轮模板，将报告 version 从 0 改为 1',{exact:true}).waitFor();
 await monitor.getByRole('button',{name:'配置执行环境',exact:true}).click();
 await page.getByRole('region',{name:'运行与资源',exact:true}).waitFor();
 await openTaskSetting(page,'监控与恢复');
 const diagnosis=await api('/api/tasks/task-2/monitor-diagnosis',{}).then(r=>r.json());assert.equal(diagnosis.status,'ready');assert.equal(diagnosis.call,before.calls);
 const repeated=await api('/api/tasks/task-2/monitor-diagnosis',{action:'analyze'}).then(r=>r.json());assert.equal(repeated.id,diagnosis.id);
 const extra=await wait(path.join(run,'input-review-ledger.json'),value=>value.calls===2);assert.equal(extra.calls,2);
 await page.locator('.task-toolbar').getByRole('button',{name:'AI 对话',exact:true}).click();
 const chat=page.getByRole('complementary',{name:'任务 AI 对话',exact:true});
 assert.equal(await page.locator('.task-chat-panel').evaluate(n=>n.matches(':modal')),false);
 const draftBox=chat.getByRole('textbox',{name:'询问 AI'});
 assert.equal(await draftBox.evaluate(input=>getComputedStyle(input.parentElement).fontSize),'0px');
 assert.equal(await draftBox.evaluate(input=>getComputedStyle(input).fontSize),'12px');
 const historyArea=page.getByRole('region',{name:'AI 对话记录',exact:true});
 const manager=page.locator('.chat-session-manager');
 const manageSessions=async()=>{await page.locator('.task-toolbar').getByRole('button',{name:'任务操作',exact:true}).click();await page.getByRole('menuitem',{name:'会话管理',exact:true}).click();};
 assert.equal(await historyArea.locator(':scope > header, [data-context]').count(),0);
 assert.equal(await historyArea.locator('.chat-sessions').count(),0);
 assert.equal(await chat.getByRole('combobox',{name:'输入用途',exact:true}).count(),0);
 assert.equal(await page.locator('.chat-workspace-switch').count(),0);
 assert.equal(await page.locator('.workspace-content').isVisible(),true);
 if(pageErrors.length)throw new Error(pageErrors.join('\n'));
 assert.equal(await historyArea.evaluate(n=>getComputedStyle(n).overflowY),'visible');
 assert.equal(await page.locator('.shared-task-input textarea:visible').count(),1);
 const model=chat.getByRole('combobox',{name:'模型',exact:true});
 const effort=chat.getByRole('combobox',{name:'推理强度',exact:true});
 const toolbar=chat.locator('.chat-composer-toolbar');
 const inputBounds=await draftBox.boundingBox(),toolbarBounds=await toolbar.boundingBox();
 assert.ok(toolbarBounds.y>=inputBounds.y+inputBounds.height-1);
 assert.equal(await toolbar.getByRole('button',{name:'发送',exact:true}).count(),1);
 assert.equal(await toolbar.getByRole('button',{name:'停止回复',exact:true}).isVisible(),false);
 assert.ok(await toolbar.evaluate(n=>n.getBoundingClientRect().right<=innerWidth));
 await model.fill('chat-selected');await effort.selectOption('high');
 assert.equal(await chat.getByText('权限 · 全部允许',{exact:true}).count(),0);
 await page.getByRole('tab',{name:'需求',exact:true}).click();await page.getByRole('button',{name:'补充需求',exact:true}).click();
 assert.equal(await draftBox.evaluate(n=>n===document.activeElement),true);
 assert.equal(await page.getByRole('textbox',{name:'补充或调整的需求',exact:true}).isVisible(),false);
 await draftBox.fill('保留菜单切换草稿');
 await page.getByRole('tab',{name:'需求',exact:true}).click();
 await page.locator('.task-toolbar').getByRole('button',{name:'AI 对话',exact:true}).click();
 assert.equal(await draftBox.inputValue(),'保留菜单切换草稿');
 await page.getByRole('button',{name:'概览',exact:true}).click();
 await page.locator('.task-button[data-task-id="task-2"]').click();
 assert.equal(await draftBox.inputValue(),'保留菜单切换草稿');
 await page.locator('.task-toolbar').getByRole('button',{name:'AI 对话',exact:true}).click();
 const work=page.locator('.task-work-area');
 const workBounds=await work.boundingBox(),chatBounds=await chat.boundingBox();
 assert.ok(workBounds.height>=120);assert.ok(Math.abs(workBounds.width-chatBounds.width)<2);assert.ok(chatBounds.y>=workBounds.y+workBounds.height-2);
 assert.equal(await page.getByRole('separator',{name:'调整 AI 对话宽度'}).count(),0);
 const records=historyArea.locator('.chat-history');
 assert.equal(await records.evaluate(n=>!!n.closest('.task-work-area')),true);
 assert.equal(await chat.locator('.chat-history').count(),0);
 assert.equal(await records.locator('summary').count(),0);
 assert.equal(await records.evaluate(n=>!!n.closest('.execution-conclusion-pane')),true);
 await page.waitForTimeout(1200);assert.equal(await chat.getByRole('textbox',{name:'询问 AI'}).isVisible(),true);assert.equal(await page.getByRole('textbox',{name:'补充或调整的需求',exact:true}).isVisible(),false);
 await page.locator('.task-toolbar').getByRole('button',{name:'AI 对话',exact:true}).click();
 assert.equal(await draftBox.inputValue(),'保留菜单切换草稿');
 assert.equal(await page.locator('.workspace-content').isVisible(),true);
 await draftBox.fill('');await draftBox.press('Enter');
 await draftBox.fill('输入法草稿');
 await draftBox.dispatchEvent('keydown',{key:'Enter',isComposing:true,bubbles:true});
 await draftBox.dispatchEvent('keydown',{key:'Enter',keyCode:229,bubbles:true});
 assert.equal(await draftBox.inputValue(),'输入法草稿');
 await draftBox.press('Shift+Enter');assert.ok((await draftBox.inputValue()).includes('\n'));
 assert.equal((await api('/api/tasks/task-2/task-chat',{}).then(r=>r.json())).messages.length,0);
 await draftBox.fill('如何修正报告？');
 await page.route('**/api/tasks/task-2/task-chat',async route=>{
  if(route.request().postDataJSON().action==='send'){await route.fulfill({status:409,body:'临时发送失败，请重试'});await page.unroute('**/api/tasks/task-2/task-chat');}
  else await route.continue();
 });
 await draftBox.press('Enter');
 await historyArea.getByRole('alert').getByText('临时发送失败，请重试',{exact:true}).waitFor();
 assert.equal(await chat.getByRole('textbox',{name:'询问 AI'}).inputValue(),'如何修正报告？');
 await draftBox.press('Enter');
 await historyArea.getByText('对话回复 如何修正报告？',{exact:true}).waitFor();
 const questionBounds=await records.locator('.chat-question').first().boundingBox();
 const roleBounds=await records.locator('.chat-role').first().boundingBox();
 assert.ok(questionBounds.x>roleBounds.x);
 assert.equal(await records.locator('.chat-role').first().textContent(),'AI');
 let conversation=await api('/api/tasks/task-2/task-chat',{}).then(r=>r.json());
 assert.equal(conversation.messages.length,1);assert.equal(conversation.messages[0].status,'ready');assert.deepEqual(conversation.messages[0].execution_options,{model:'chat-selected',reasoning_effort:'high'});
 const first=conversation.messages[0],request={action:'send',revision:conversation.revision,id:first.id,text:first.text,execution_options:first.execution_options};
 assert.equal((await api('/api/tasks/task-2/task-chat',request)).status,200);
 assert.equal((await api('/api/tasks/task-2/task-chat',{...request,text:'异文'})).status,409);
 assert.equal((await api('/api/tasks/task-2/task-chat',{...request,id:'new',revision:'obsolete'})).status,409);
 await chat.getByRole('textbox',{name:'询问 AI'}).fill('追问验证方式');
 await chat.getByRole('button',{name:'发送',exact:true}).click();
 await historyArea.getByText('对话回复 追问验证方式',{exact:true}).waitFor();
 await chat.getByRole('textbox',{name:'询问 AI'}).fill('慢速取消');
 await chat.getByRole('button',{name:'发送',exact:true}).click();
 await historyArea.getByRole('status',{name:'AI 正在生成',exact:true}).waitFor();
 assert.equal(await historyArea.getByText('等待 AI 回复',{exact:true}).count(),0);
 await historyArea.getByText('正在核对原始记录',{exact:true}).waitFor();
 assert.equal((await api('/api/tasks/task-2/task-chat',{}).then(r=>r.json())).busy,true);
 assert.equal(await historyArea.locator('article').last().evaluate(n=>getComputedStyle(n).borderBottomWidth),'0px');
 assert.equal(await chat.evaluate(n=>getComputedStyle(n).borderTopWidth),'0px');
 if(process.env.AUTO_MONITOR_UI_SCREENSHOTS)await page.screenshot({path:path.join(process.env.AUTO_MONITOR_UI_SCREENSHOTS,'live-output-'+width+'.png')});
 const indicator=historyArea.locator('.chat-activity:not([hidden])');await indicator.locator('time').getByText(/\d+s/).waitFor();
 assert.notEqual(await indicator.locator('i').first().evaluate(n=>getComputedStyle(n).animationName),'none');
 await page.emulateMedia({reducedMotion:'reduce'});
 assert.equal(await indicator.locator('i').first().evaluate(n=>getComputedStyle(n).animationName),'none');
 await page.emulateMedia({reducedMotion:'no-preference'});
 assert.equal(await toolbar.getByRole('button',{name:'发送',exact:true}).isVisible(),false);
 assert.equal(await toolbar.getByRole('button',{name:'停止回复',exact:true}).isVisible(),true);
 assert.equal((await api('/api/tasks/task-2/start',{})).status,409);
 assert.equal((await api('/api/tasks/task-2/replan-recovery',{revision:'old',request:'不要启动'})).status,409);
 assert.equal((await api('/api/tasks/task-2/monitor-diagnosis',{action:'analyze'})).status,409);
 await chat.getByRole('button',{name:'停止回复',exact:true}).click();
 await historyArea.getByText('可继续提问',{exact:true}).waitFor();
 conversation=await api('/api/tasks/task-2/task-chat',{}).then(r=>r.json());
 assert.equal(conversation.messages.length,3);assert.equal(conversation.messages[2].status,'failed');
 assert.equal(conversation.messages[2].live_output,'正在核对原始记录');
 if(width===1100){
  await draftBox.fill('慢速存储失败');await draftBox.press('Enter');
  await page.waitForFunction(async()=>{const r=await fetch('/api/tasks/task-2/task-chat',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({action:'get'})}).then(r=>r.json());return r.busy&&r.messages.at(-1)?.text==='慢速存储失败'&&r.messages.at(-1)?.live_output;});
  const progressing=await api('/api/tasks/task-2/task-chat',{}).then(r=>r.json());
  const latest=progressing.messages.at(-1),previewFile=path.join(latest.logs,'live-output.json');
  assert.equal(latest.text,'慢速存储失败');
  await wait(previewFile,row=>Boolean(row.text));
  await rm(previewFile);await mkdir(previewFile);
  await wait(path.join(latest.logs,'status.json'),row=>row.status==='failed'&&row.error.includes('无法保存对话实时输出'));
  await rm(previewFile,{recursive:true});await manageSessions();await manager.getByRole('button',{name:'刷新对话',exact:true}).click();await manager.getByRole('button',{name:'关闭会话管理',exact:true}).click();
  await historyArea.getByText(/无法保存对话实时输出/).first().waitFor();
 }

 await draftBox.fill('模拟上下文超限');
 await draftBox.press('Enter');
 await historyArea.getByRole('button',{name:'压缩上下文后重试',exact:true}).waitFor();
 await historyArea.getByText('上下文超限，完整证据已保留。请压缩上下文后重试，或新建会话发送当前问题。',{exact:true}).waitFor();
 await historyArea.getByRole('button',{name:'压缩上下文后重试',exact:true}).click();
 assert.equal(await draftBox.inputValue(),'模拟上下文超限');
 await draftBox.clear();

 await draftBox.fill('模拟报告绑定不匹配');await draftBox.press('Enter');
 await historyArea.locator('.chat-message-error').getByText(/对话报告绑定不匹配：task_id、candidate_id/).waitFor();
 const bindingFailure=await api('/api/tasks/task-2/task-chat',{}).then(r=>r.json());
 assert.equal(bindingFailure.messages.at(-1).status,'failed');
 assert.ok(bindingFailure.messages.at(-1).error.includes('task_id, candidate_id, or input_revision does not match'));
 await draftBox.fill('模拟报告格式错误');await draftBox.press('Enter');
 await historyArea.locator('.chat-message-error').getByText('unsupported protocol version',{exact:true}).waitFor();

 await draftBox.fill('完整正文验证');await draftBox.press('Enter');
 const fullAnswer=historyArea.locator('article').filter({has:page.locator('.chat-question').getByText('完整正文验证',{exact:true})}).locator('.chat-answer');
 await fullAnswer.getByText(/完整正文结束[\s\S]*对话回复 完整正文验证/).waitFor();
 assert.ok((await fullAnswer.textContent()).includes('Task<Void, Never> 与中文换行内容 '.repeat(500)));
 assert.equal(await fullAnswer.evaluate(n=>n.scrollWidth<=n.clientWidth+1),true);
 assert.equal(await fullAnswer.evaluate(n=>n.getBoundingClientRect().right<=innerWidth),true);
 const dimensions=width===1100?[{width:1229,height:900},{width:1229,height:480},{width:1229,height:1300},{width:1229,height:700}]:[{width:390,height:900},{width:390,height:640}];
 for(const viewport of dimensions){
  await page.setViewportSize(viewport);await draftBox.focus();
  const feed=page.locator('.execution-conclusion-pane');
  await feed.evaluate(n=>n.scrollTop=n.scrollHeight);
  await page.mouse.move(viewport.width-3,viewport.height-3);await page.mouse.wheel(0,2000);await page.waitForTimeout(100);
  const geometry=await page.evaluate(()=>({viewport:innerHeight,document:document.documentElement.scrollHeight,scrollY,header:document.querySelector('.workspace-bar').getBoundingClientRect().toJSON(),input:document.querySelector('.shared-task-input').getBoundingClientRect().toJSON(),feed:document.querySelector('.execution-conclusion-pane').getBoundingClientRect().toJSON(),text:document.querySelector('.task-chat-history-area [data-status]').textContent}));
  assert.equal(geometry.scrollY,0,JSON.stringify(geometry));
  assert.ok(geometry.document<=geometry.viewport+1,JSON.stringify(geometry));
  assert.ok(geometry.header.top>=0&&geometry.header.bottom<=geometry.viewport,JSON.stringify(geometry));
  assert.ok(geometry.input.top>=0&&geometry.input.bottom<=geometry.viewport,JSON.stringify(geometry));
  assert.ok(geometry.feed.height>=40,JSON.stringify(geometry));
  assert.equal(geometry.text,'可继续提问');
  await fullAnswer.getByText(/完整正文结束[\s\S]*对话回复 完整正文验证/).waitFor();
  if(process.env.AUTO_MONITOR_UI_SCREENSHOTS)await page.screenshot({path:path.join(process.env.AUTO_MONITOR_UI_SCREENSHOTS,'viewport-'+viewport.width+'-'+viewport.height+'.png')});
 }
 await page.setViewportSize({width,height:900});


 const transcript=page.locator('.execution-conclusion-pane');
 assert.equal(await historyArea.locator('[data-messages]').evaluate(n=>getComputedStyle(n).overflowY),'visible');
 assert.equal(await page.getByRole('button',{name:'重新规划任务',exact:true}).count(),0);
 await transcript.evaluate(n=>{n.scrollTop=20;});
 const readingPosition=await transcript.evaluate(n=>n.scrollTop);
 assert.ok(readingPosition>0);
 assert.equal(await historyArea.isVisible(),true);
 assert.equal(await page.locator('.workspace-content').isVisible(),true);
 if(process.env.AUTO_MONITOR_UI_SCREENSHOTS)await page.screenshot({path:path.join(process.env.AUTO_MONITOR_UI_SCREENSHOTS,'workspace-history-'+width+'.png')});
 await historyArea.getByText('对话回复 追问验证方式',{exact:true}).waitFor();
 let historyReads=0;
 const countHistory=request=>{if(request.url().endsWith('/task-2/task-chat')&&request.postDataJSON()?.action==='get')historyReads++;};
 page.on('request',countHistory);
 await manageSessions();
 await page.route('**/task-2/task-chat',route=>route.request().postDataJSON()?.action==='get'?route.fulfill({status:503,contentType:'application/json',body:JSON.stringify({error:'对话读取暂时失败'})}):route.continue());
 await manager.getByRole('button',{name:'刷新对话',exact:true}).click();
 await historyArea.locator('[data-error]').getByText(/对话读取暂时失败/).waitFor();
 await page.unroute('**/task-2/task-chat');
 historyReads=0;
 await manager.getByRole('button',{name:'刷新对话',exact:true}).click();
 await page.waitForTimeout(1400);
 assert.equal(historyReads,1);
 page.off('request',countHistory);
 await manager.getByRole('button',{name:'关闭会话管理',exact:true}).click();
 await historyArea.locator('article').filter({has:page.locator('.chat-question').getByText('慢速取消',{exact:true})}).getByRole('button',{name:'重试此问题',exact:true}).click();
 assert.equal(await draftBox.inputValue(),'慢速取消');

 if(process.env.AUTO_MONITOR_UI_COVERAGE)await writeFile(path.join(process.env.AUTO_MONITOR_UI_COVERAGE,'chat-before-reload-'+width+'.json'),JSON.stringify(await page.coverage.stopJSCoverage()));
 await page.reload();
 if(process.env.AUTO_MONITOR_UI_COVERAGE)await page.coverage.startJSCoverage({resetOnNavigation:false});
 await page.locator('.task-button').filter({hasText:'修正候选报告'}).click();
 await page.locator('.task-toolbar').getByRole('button',{name:'AI 对话',exact:true}).click();

 assert.equal(await model.inputValue(),'chat-selected');assert.equal(await effort.inputValue(),'high');
 await historyArea.getByText('对话回复 追问验证方式',{exact:true}).waitFor();
 assert.ok(await chat.evaluate(node=>node.getBoundingClientRect().right<=innerWidth));

 await historyArea.getByRole('button',{name:'修正角色报告',exact:true}).click();
 assert.equal(await page.locator('.task-management').evaluate(n=>n.matches(':modal')),false);
 const inlineInput=page.getByLabel('修正后的角色报告（JSON）',{exact:true});
 await page.waitForFunction(()=>!document.querySelector('.task-management textarea')?.disabled);
 const inlineOriginal=await inlineInput.inputValue();await inlineInput.fill('保留修正草稿');
 await page.getByRole('tab',{name:'执行',exact:true}).click();await page.keyboard.press('Escape');assert.equal(await inlineInput.inputValue(),'保留修正草稿');
 await inlineInput.fill(inlineOriginal);
 if(process.env.AUTO_MONITOR_UI_SCREENSHOTS)await page.screenshot({path:path.join(process.env.AUTO_MONITOR_UI_SCREENSHOTS,'chat-workspace-'+width+'.png')});
 await page.getByRole('dialog',{name:'修正角色报告',exact:true}).getByRole('button',{name:'关闭',exact:true}).click();
 assert.deepEqual(JSON.parse(await readFile(workflow,'utf8')),before);
 await page.locator('.task-toolbar').getByRole('button',{name:'AI 对话',exact:true}).click();
 await transcript.evaluate(n=>{n.scrollTop=30;});
 await manageSessions();
 await manager.getByRole('button',{name:'新建会话',exact:true}).scrollIntoViewIfNeeded();
 const sessionPosition=await transcript.evaluate(n=>n.scrollTop);
 const legacySession=await manager.getByRole('combobox',{name:'会话',exact:true}).inputValue();
 await chat.getByRole('textbox',{name:'询问 AI'}).fill('原会话草稿');
 await manager.getByRole('button',{name:'新建会话',exact:true}).click();
 await page.waitForFunction(old=>document.querySelector('.chat-session-manager .chat-sessions select').value!==old,legacySession);
 const newSession=await manager.getByRole('combobox',{name:'会话',exact:true}).inputValue();
 await chat.getByRole('textbox',{name:'询问 AI'}).fill('新会话草稿');
 await manager.getByRole('combobox',{name:'会话',exact:true}).selectOption(legacySession);
 assert.equal(await chat.getByRole('textbox',{name:'询问 AI'}).inputValue(),'原会话草稿');
 await historyArea.getByText('对话回复 追问验证方式',{exact:true}).waitFor();
 await page.waitForFunction(position=>document.querySelector('.execution-conclusion-pane').scrollTop===position,sessionPosition);
 assert.equal(await transcript.evaluate(n=>n.scrollTop),sessionPosition);
 await manager.getByRole('combobox',{name:'会话',exact:true}).selectOption(newSession);
 assert.equal(await chat.getByRole('textbox',{name:'询问 AI'}).inputValue(),'新会话草稿');
 await manager.getByRole('button',{name:'刷新对话',exact:true}).click();
 let systemDialogs=0;const rejectSystemDialog=dialog=>{systemDialogs++;void dialog.dismiss();};page.on('dialog',rejectSystemDialog);
 await manager.getByRole('button',{name:'删除会话',exact:true}).click();
 const confirmation=manager.getByRole('region',{name:'确认会话操作',exact:true});
 await confirmation.getByRole('button',{name:'取消',exact:true}).click();
 assert.equal(await manager.getByRole('combobox',{name:'会话',exact:true}).inputValue(),newSession);
 assert.equal(await chat.getByRole('textbox',{name:'询问 AI'}).inputValue(),'新会话草稿');
 await manager.getByRole('button',{name:'删除会话',exact:true}).click();
 await manager.getByRole('combobox',{name:'会话',exact:true}).selectOption(legacySession);
 await confirmation.waitFor({state:'hidden'});
 await manager.getByRole('combobox',{name:'会话',exact:true}).selectOption(newSession);
 let deleteCalls=0, rejectDeletion=true;
 const chatRoute='**/api/tasks/task-2/task-chat';
 const inspectDeletion=async route=>{
  if(route.request().postDataJSON()?.action==='delete'){
   deleteCalls++;
   if(rejectDeletion){await route.fulfill({status:409,contentType:'text/plain',body:'会话删除暂时失败'});return;}
  }
  await route.continue();
 };
 await page.route(chatRoute,inspectDeletion);
 await manager.getByRole('button',{name:'删除会话',exact:true}).click();
 await confirmation.getByRole('button',{name:'确认删除会话',exact:true}).click();
 await historyArea.getByRole('alert').getByText('会话删除暂时失败',{exact:true}).waitFor();
 assert.equal(await chat.getByRole('textbox',{name:'询问 AI'}).inputValue(),'新会话草稿');
 assert.equal(await manager.getByRole('combobox',{name:'会话',exact:true}).inputValue(),newSession);
 rejectDeletion=false;
 await manager.getByRole('button',{name:'删除会话',exact:true}).click();
 await confirmation.getByRole('button',{name:'确认删除会话',exact:true}).evaluate(button=>{button.click();button.click();});
 await page.waitForFunction(id=>![...document.querySelector('.chat-session-manager .chat-sessions select').options].some(o=>o.value===id),newSession);
 assert.equal(deleteCalls,2);await page.unroute(chatRoute,inspectDeletion);
 assert.equal(await chat.getByRole('textbox',{name:'询问 AI'}).inputValue(),'原会话草稿');
 await manager.getByRole('button',{name:'清理历史',exact:true}).click();
 await confirmation.getByRole('button',{name:'确认清理历史',exact:true}).click();
 assert.equal(systemDialogs,0);page.off('dialog',rejectSystemDialog);
 await page.waitForFunction(()=>!document.querySelector('.task-chat-history-area [data-messages] article'));
 assert.deepEqual(JSON.parse(await readFile(workflow,'utf8')),before);

 await openTaskSetting(page,'监控与恢复');
 await monitor.getByText('查看依据与原始日志',{exact:true}).click();
 await monitor.getByText('当前报告与模板',{exact:true}).waitFor();
 await monitor.getByRole('button',{name:'打开报告修正',exact:true}).click();
 const correction=page.getByRole('dialog',{name:'修正角色报告',exact:true});
 await correction.getByRole('button',{name:'关闭',exact:true}).click();
 await page.getByRole('tab',{name:'执行',exact:true}).click();
 await page.locator('#task-search').fill('task-2');await page.getByRole('combobox',{name:'筛选任务状态'}).selectOption('attention');await page.locator('.task-button[data-task-id="task-2"]:visible').waitFor();
 await page.locator('#task-search').fill('不存在');await page.getByRole('status').getByText('没有匹配的任务',{exact:true}).waitFor();await page.locator('#task-search').clear();await page.getByRole('combobox',{name:'筛选任务状态'}).selectOption('');
 await page.getByRole('button',{name:'查看错误与修正',exact:true}).click();const input=page.getByLabel('修正后的角色报告（JSON）',{exact:true});await page.waitForFunction(()=>!document.querySelector('.task-management textarea')?.disabled);const original=JSON.parse(await input.inputValue());assert.equal(original.version,0);const draft=await api('/api/tasks/task-2/report-draft',{}).then(r=>r.json());const guide=page.locator('.correction-guide');await guide.getByRole('heading',{name:'错误与修正指导'}).waitFor();await guide.getByText('查看本轮 JSON 模板',{exact:true}).click();assert.equal(await guide.locator('details').first().locator('pre').isVisible(),true);assert.equal(draft.template.version,1);assert.equal(draft.template.input_revision,original.input_revision);await guide.getByText('查看原始报告',{exact:true}).click();assert.equal(JSON.parse(await guide.locator('details').last().locator('pre').textContent()).version,0);
 const stale=await api('/api/tasks/task-2/retry-report',{report:{...original,version:1},revision:'outdated'});assert.equal(stale.status,409);assert.equal(JSON.parse(await readFile(workflow,'utf8')).calls,6);
 await input.fill('{');await page.getByRole('button',{name:'保存修正',exact:true}).click();await page.locator('.task-management [role="alert"]').filter({hasText:/JSON|Unexpected|Expected/}).waitFor();assert.equal(await input.inputValue(),'{');
 const invalid={...original,version:1,input_revision:'wrong-input'};await input.fill(JSON.stringify(invalid));await page.getByRole('button',{name:'保存修正',exact:true}).click();await page.locator('.task-management [role="alert"]').filter({hasText:/版本|校验/}).waitFor();assert.equal(JSON.parse(await input.inputValue()).input_revision,'wrong-input');
 await page.getByRole('dialog',{name:'修正角色报告',exact:true}).getByRole('button',{name:'关闭',exact:true}).click();await page.getByRole('button',{name:'任务操作',exact:true}).click();await page.getByRole('menu',{name:'任务操作',exact:true}).getByRole('menuitem',{name:'修正角色报告',exact:true}).click();const raw=await readFile(path.join(run,'turns/000006/report.json'),'utf8');await input.fill(JSON.stringify({...original,version:1,summary:'修正结构后沿原候选继续验收'},null,2));
 if(process.env.AUTO_MONITOR_UI_SCREENSHOTS){await input.scrollIntoViewIfNeeded();await page.screenshot({path:path.join(process.env.AUTO_MONITOR_UI_SCREENSHOTS,`report-correction-${width}.png`)});}
 await page.getByRole('button',{name:'保存并续审',exact:true}).click();await wait(taskFile,r=>r.task.status==='Succeeded');const after=JSON.parse(await readFile(workflow,'utf8'));assert.equal(after.calls,before.calls+2);assert.equal(after.deliveries.filter(r=>r.kind==='candidate'&&r.task_id==='BUILD').length,1);assert.equal(after.binding.input_revision,before.binding.input_revision);assert.equal(after.binding.run_id,before.binding.run_id);assert.equal(await readFile(path.join(project,'app.txt'),'utf8'),'delivered');assert.equal(await readFile(path.join(run,'turns/000006/report.json'),'utf8'),raw);const audits=await readdir(path.join(run,'report-corrections'));assert.equal(audits.length,1);const audit=JSON.parse(await readFile(path.join(run,'report-corrections',audits[0]),'utf8'));assert.deepEqual(audit.binding,before.binding);assert.equal(audit.original.version,0);assert.equal(audit.replacement.version,1);assert.equal(audit.revision,draft.revision);assert.equal(git('status','--porcelain'),'');assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),true);assert.deepEqual(pageErrors,[]);
 for(const name of ['批量清理一','批量清理二']){const result=await api('/api/tasks',{name,modules:[{name:'command',program:process.execPath,cwd:project,args:['--version']}]});assert.equal(result.status,201);const task=await result.json();assert.equal((await api('/api/tasks/'+task.id+'/archive',{})).status,200);}
 await page.getByRole('button',{name:'查看归档',exact:true}).click();await page.locator('.archive-row').filter({hasText:'批量清理一'}).waitFor();await page.getByRole('button',{name:'清空归档任务',exact:true}).click();await page.getByText('暂无归档任务',{exact:true}).waitFor();assert.equal((await fetch(url+'/api/tasks').then(r=>r.json())).length,1);assert.deepEqual(await readdir(path.join(state,'native-archive')),[]);assert.deepEqual(pageErrors,[]);
 // Preserve an unrun task checkout, then reproduce external branch cleanup.
 const disposable=await api('/api/tasks',{name:'分离 HEAD 删除回归',agent:{cwd:project,requirement:'只验证任务删除',worker:role,reviewer:role}});
 assert.equal(disposable.status,201);const disposableId=(await disposable.json()).id;
 const disposableRun=path.join(state,'native-runs',disposableId),checkout=path.join(disposableRun,'checkout');
 const taskBranch=execFileSync('git',['-C',checkout,'symbolic-ref','--short','HEAD'],{encoding:'utf8'}).trim();
 execFileSync('git',['-C',checkout,'checkout','--detach']);git('branch','-D',taskBranch);git('branch','-m','main','renamed-main');
 const sourceHead=git('rev-parse','HEAD');
 if(process.env.AUTO_MONITOR_UI_COVERAGE){await mkdir(process.env.AUTO_MONITOR_UI_COVERAGE,{recursive:true});await writeFile(path.join(process.env.AUTO_MONITOR_UI_COVERAGE,`management-before-reload-${width}-${Date.now()}.json`),JSON.stringify(await page.coverage.stopJSCoverage()));}await page.reload();if(process.env.AUTO_MONITOR_UI_COVERAGE)await page.coverage.startJSCoverage({resetOnNavigation:false});await page.locator('.task-button').filter({hasText:'分离 HEAD 删除回归'}).click();
 await page.locator('.task-button').filter({hasText:'修正候选报告'}).click();
 await page.getByRole('tab',{name:'需求',exact:true}).click();
 const disposableButton=page.locator('.task-button').filter({hasText:'分离 HEAD 删除回归'});
 const deletePath=`**/api/tasks/${disposableId}/delete`;
 let rejectDeleteRequest,deleteRequests=0;
 const pendingDelete=new Promise(resolve=>{rejectDeleteRequest=resolve;});
 const rejectDelete=async route=>{
  deleteRequests++;
  await pendingDelete;
  await route.fulfill({status:409,contentType:'text/plain',body:'删除暂时失败'});
 };
 await page.route(deletePath,rejectDelete);
 const deleteStarted=page.waitForRequest(request=>request.url().endsWith('/'+disposableId+'/delete'));
 await disposableButton.click();
 await disposableButton.click({button:'right'});
 page.once('dialog',dialog=>dialog.accept());
 await page.getByRole('menuitem',{name:'删除任务',exact:true}).click();
 await deleteStarted;
 try{
  const pendingActions=page.locator('dialog.task-management .management-actions button[data-action="delete"]:disabled');
  await pendingActions.waitFor({state:'attached'});
  await pendingActions.dispatchEvent('click');
 }finally{
  rejectDeleteRequest();
 }
 await page.locator('#notice').getByText('删除暂时失败',{exact:true}).waitFor();
 assert.equal(deleteRequests,1);
 assert.equal(await disposableButton.isVisible(),true);
 await page.unroute(deletePath,rejectDelete);
 await page.locator('.task-button').filter({hasText:'修正候选报告'}).click();
 await page.getByRole('tab',{name:'需求',exact:true}).click();
 await page.evaluate(()=>{
  window.detailReplacements=0;
  new MutationObserver(records=>window.detailReplacements+=records.length)
   .observe(document.querySelector('#task-detail'),{childList:true});
 });
 await disposableButton.click({button:'right'});
 page.once('dialog',dialog=>dialog.accept());
 await page.getByRole('menuitem',{name:'删除任务',exact:true}).click();
 await page.locator('.task-button').filter({hasText:'分离 HEAD 删除回归'}).waitFor({state:'detached'});
 assert.equal((await fetch(url+'/api/tasks').then(r=>r.json())).length,1);
 assert.equal(await page.getByRole('tab',{name:'需求',exact:true}).getAttribute('aria-selected'),'true');
 assert.equal(await page.evaluate(()=>window.detailReplacements),0);
 await assert.rejects(readFile(path.join(state,'native-tasks',`${disposableId}.json`)),{code:'ENOENT'});
 await assert.rejects(readdir(disposableRun),{code:'ENOENT'});
 assert.equal(git('rev-parse','HEAD'),sourceHead);assert.equal(await readFile(path.join(project,'app.txt'),'utf8'),'delivered');
 assert.equal(git('branch','--show-current').trim(),'renamed-main');assert.deepEqual(pageErrors,[]);

 const next=await api('/api/tasks',{name:'保留的任务',modules:[{name:'command',program:process.execPath,cwd:project,args:['--version']}]});
 assert.equal(next.status,201);
 if(process.env.AUTO_MONITOR_UI_COVERAGE){
  await writeFile(path.join(process.env.AUTO_MONITOR_UI_COVERAGE,`management-before-final-reload-${width}.json`),JSON.stringify(await page.coverage.stopJSCoverage()));
  await page.coverage.startJSCoverage({resetOnNavigation:false});
 }
 await page.reload();
 await page.locator('.task-button').filter({hasText:'修正候选报告'}).click();
 await page.evaluate(()=>{
  window.detailReplacements=0;
  new MutationObserver(records=>window.detailReplacements+=records.length)
   .observe(document.querySelector('#task-detail'),{childList:true});
 });
 await taskMenu(page,'删除任务');
 await page.getByRole('region',{name:'保留的任务',exact:true}).waitFor();
 assert.equal(await page.evaluate(()=>window.detailReplacements),1);
 const polled=page.waitForResponse(response=>response.url().endsWith('/api/tasks')&&response.request().method()==='GET');
 await page.evaluate(()=>document.dispatchEvent(new Event('visibilitychange')));
 await polled;
 assert.equal(await page.evaluate(()=>window.detailReplacements),1);
 if(width===1100){
  const notice=await page.evaluate(async()=>{
   const {taskManagement}=await import('/task-management-ui.js');
   const operation={taskOperation:async()=>{throw '任务操作失败';}};
   return new Promise(resolve=>{
    const panel=taskManagement({id:'test',kind:'command'},operation,()=>{},()=>{},message=>{
     panel.remove();
     resolve(message);
    });
    document.body.append(panel);
    panel.querySelector('button[data-action="delete"]').click();
   });
  });
  assert.equal(notice,'任务操作失败');
  await page.evaluate(async()=>{
   const {taskManagement}=await import('/task-management-ui.js');
   const template={version:1,action:'dispatch',task_id:'',candidate_id:'',input_revision:'current',plan:[]};
   const error='report-format: plan[1].test_files (T-6): "Tests.swift" already belongs to T-4';
   const transport={async taskOperation(){return {available:true,can_edit:true,revision:'draft',stage:'plan_assignments',call:2,template,report:template,error};}};
   const panel=taskManagement({id:'example',kind:'agent'},transport,()=>{},()=>{},()=>{});
   document.body.append(panel);panel.openCorrection();
  });
  const guide=page.getByRole('dialog',{name:'修正角色报告',exact:true}).locator('.correction-guide');
  await guide.getByText(/Tests.swift.*already belongs to T-4/).waitFor();
  await guide.getByText(/从重复派单的 test_files 移除该路径，在 check_ids 引用相应回归检查/).waitFor();
  await guide.getByText(/inputs、outputs 为字符串/).waitFor();
 }
});
