// Updated acceptance for the single composer and unified page; frozen predecessor retained.
import test from 'node:test';
import assert from 'node:assert/strict';
import {spawn,execFileSync} from 'node:child_process';
import {createInterface} from 'node:readline';
import {mkdtemp,mkdir,writeFile,chmod,rm} from 'node:fs/promises';
import path from 'node:path';
const {chromium}=await import(process.env.PLAYWRIGHT_MODULE||'playwright');
for(const width of [1100,390]) test('runtime chat, tools, errors and unified feed '+width,{timeout:60000},async t=>{
 const root=await mkdtemp('/tmp/am-runtime-chat-'),project=path.join(root,'project');await mkdir(project);
 const git=(...args)=>execFileSync('git',['-C',project,...args],{stdio:'ignore'});git('init','-b','main');git('config','user.name','测试');git('config','user.email','test@localhost');await writeFile(path.join(project,'README.md'),'initial');git('add','.');git('commit','-m','初始化测试');
 const role=path.join(root,'role.py');await writeFile(role, '#!/usr/bin/python3\n'+[
 'import json,pathlib,sys,time',
 'sys.stdin.read()',
 'out=pathlib.Path(sys.argv[sys.argv.index("-o")+1])',
 'c=json.loads((out.parent/"context.json").read_text()); r=c["report_template"]',
 'q=c.get("input_analysis",{}).get("diagnosis",{}).get("conversation",{}).get("question","")',
 'if q=="503":',
 ' print(json.dumps({"type":"turn.failed","error":{"message":"unexpected status 503 Service Unavailable, request id: browser-503"}}),flush=True);sys.exit(1)',
 'print(json.dumps({"type":"item.started","item":{"id":"shell","type":"command_execution","command":"read test evidence","status":"in_progress"}}),flush=True)',
 'time.sleep(1.8 if q=="first" else 0.05)',
 'print(json.dumps({"type":"item.completed","item":{"id":"shell","type":"command_execution","command":"read test evidence","aggregated_output":"actual output","exit_code":0,"status":"completed"}}),flush=True)',
 'r.update(action="dispatch",plan=[],modules=[],summary="已完成 "+q,requests=["下一步"]);out.write_text(json.dumps(r))'
 ].join('\n'));await chmod(role,0o755);
 const server=spawn(process.env.AUTO_MONITOR_WEB_BIN||path.resolve('target/debug/auto-monitor-web'),['--bind','127.0.0.1:0','--data-dir',path.join(root,'data')]);let stderr='';server.stderr.on('data',b=>stderr+=b);
 const url=await new Promise((resolve,reject)=>{createInterface({input:server.stdout}).on('line',line=>{if(line.startsWith('Listening on '))resolve(line.slice(13));});server.on('error',reject);});
 const browser=await chromium.launch({executablePath:'/usr/bin/google-chrome',headless:true,args:['--no-sandbox']});t.after(async()=>{await browser.close();server.kill();await new Promise(r=>server.once('exit',r));await rm(root,{recursive:true,force:true});});
 const api=async(route,body)=>{const r=await fetch(url+route,{method:'POST',headers:{'content-type':'application/json',origin:url},body:JSON.stringify(body)});assert.ok(r.ok,await r.clone().text());const text=await r.text();return text?JSON.parse(text):null;};
 const cfg={program:role,provider:'codex',connection_mode:'cli'};await api('/api/tasks',{name:'统一消息验收',agent:{task_type:'documentation',requirement:'保持消息',cwd:project,worker:cfg,reviewer:cfg,max_agent_calls:100}});await api('/api/tasks/task-1/stop',{});
 const page=await browser.newPage({viewport:{width,height:900}});const errors=[];page.on('pageerror',e=>errors.push(String(e)));if(process.env.AUTO_MONITOR_UI_COVERAGE)await page.coverage.startJSCoverage({resetOnNavigation:false});await page.goto(url);await page.getByRole('button',{name:'统一消息验收',exact:true}).click();
 const motion=await page.evaluate(()=>{const host=document.createElement('div');host.innerHTML='<span class="loading"></span><div id="running-tasks"><span>运行中</span></div><div class="execution-dashboard" data-active="true"><span class="execution-signal">运行中</span></div><span class="task-phase" data-active="true">运行中</span><span class="chat-activity-dots"><i></i></span>';document.body.append(host);const infinite=host.getAnimations({subtree:true}).filter(animation=>animation.effect.getTiming().iterations===Infinity).length;host.remove();return infinite;});assert.equal(motion,0,'静止运行状态不应持续重绘');
 // Reproduce backdrop dismissal through the actual settings and creation entry points.
 await page.locator('#agent-settings').click();const settings=page.locator('#settings-dialog');await settings.waitFor();await settings.getByText('执行器与模型',{exact:true}).click();assert.equal(await settings.isVisible(),true);await page.mouse.click(4,4);await settings.waitFor({state:'hidden'});
 await page.locator('#create-task').click();const create=page.locator('#create-dialog');await create.waitFor();const rect=await create.boundingBox();await page.mouse.move(rect.x+30,rect.y+30);await page.mouse.down();await page.mouse.move(4,4);await page.mouse.up();assert.equal(await create.isVisible(),true);await page.mouse.click(4,4);await create.waitFor({state:'hidden'});
 const dismissChecks=await page.evaluate(async()=>{
  const {initializeDialogDismiss}=await import('/layout.js');initializeDialogDismiss();initializeDialogDismiss();
  const a=document.createElement('dialog'),b=document.createElement('dialog');a.textContent='bottom';b.textContent='top';document.body.append(b,a);a.showModal();b.showModal();
  const click=(dialog,id=1)=>{dialog.dispatchEvent(new PointerEvent('pointerdown',{bubbles:true,pointerId:id,isPrimary:true,button:0,clientX:0,clientY:0}));dialog.dispatchEvent(new PointerEvent('pointerup',{bubbles:true,pointerId:id,isPrimary:true,button:0,clientX:0,clientY:0}));dialog.dispatchEvent(new PointerEvent('click',{bubbles:true,cancelable:true,pointerId:id,isPrimary:true,button:0,clientX:0,clientY:0}));};
  click(b);const topOnly=!b.open&&a.open&&b.returnValue==='cancel';
  a.dispatchEvent(new PointerEvent('pointerdown',{bubbles:true,pointerId:2,isPrimary:true,button:0,clientX:0,clientY:0}));a.dispatchEvent(new PointerEvent('pointercancel',{bubbles:true,pointerId:2}));a.dispatchEvent(new PointerEvent('click',{bubbles:true,pointerId:2,clientX:0,clientY:0}));const cancelled=a.open;
  a.close();b.show();click(b);const nonmodal=b.open;b.close();a.remove();b.remove();return {topOnly,cancelled,nonmodal};
 });for(const [name,passed] of Object.entries(dismissChecks))assert.equal(passed,true,name);
 const input=page.locator('[data-chat-form] textarea'),send=page.getByRole('button',{name:'发送',exact:true});await input.fill('first');await page.waitForFunction(()=>!document.querySelector('[data-chat-form] button[type=submit]').disabled);await input.press('Shift+Enter');assert.equal(await page.locator('.chat-question').filter({hasText:'first'}).count(),0);await input.fill('first');await input.dispatchEvent('keydown',{key:'Enter',code:'Enter',isComposing:true,keyCode:229});assert.equal(await page.locator('.chat-question').filter({hasText:'first'}).count(),0);await input.press('Enter');await page.getByRole('button',{name:'停止回复',exact:true}).waitFor();await input.press('Enter');assert.equal(await page.locator('.chat-question').count(),1);await input.fill('second');await send.click();await page.locator('[data-messages] article').filter({has:page.locator('.chat-question', {hasText:'second'})}).getByText('排队中',{exact:true}).waitFor();await input.fill('保留草稿');
 await page.getByText('已完成 second',{exact:true}).waitFor({timeout:20000});assert.equal(await input.inputValue(),'保留草稿');assert.equal(await page.locator('.chat-question').filter({hasText:'first'}).count(),1);
 assert.equal(await page.locator('.chat-role').filter({hasText:/^AI$/}).count(),0);
 const tools=page.locator('.chat-tools details');await tools.first().locator('summary').click();await tools.first().getByText('actual output',{exact:false}).waitFor();assert.ok((await tools.first().textContent()).includes('成功'));
 await input.fill('503');await send.click();await page.getByText(/原始错误：unexpected status 503 Service Unavailable, request id: browser-503/).waitFor();assert.equal(await page.locator('.task-actions').getByRole('button',{name:'AI 对话',exact:true}).count(),0);assert.equal(await page.getByRole('button',{name:'修正角色报告',exact:true}).count(),0);
 await page.locator('.task-button[aria-pressed="true"]').click({button:'right'});await page.getByRole('menuitem',{name:'会话管理',exact:true}).waitFor();const menu=page.getByRole('menu',{name:'任务操作',exact:true});const bounds=await menu.boundingBox();assert.ok(bounds.x>=0&&bounds.x+bounds.width<=width+1);await page.keyboard.press('Escape');
 await page.getByRole('tab',{name:'执行',exact:true}).click();assert.equal(await page.getByRole('menuitemradio',{name:'执行过程',exact:true}).count(),0);assert.equal(await page.locator('.chat-question').filter({hasText:'first'}).isVisible(),true);
 const failedDashboard=await page.evaluate(async()=>{
  const {executionDashboard}=await import('/workspace-ui.js');
  const {taskMonitorPanel}=await import('/supervision-ui.js');
  const task={id:'failure-check',kind:'agent',name:'故障检查',status:'Failed',modules:[],workflow:{phase:'review',calls:1,error:'role failed'}};
  const dashboard=executionDashboard(task),monitor=taskMonitorPanel(task,{taskOperation:async()=>({})});
  const result=dashboard.panel.textContent.includes('role failed')&&monitor.querySelector('[data-correct]').hidden;
  dashboard.panel.remove();monitor.remove();return result;
 });assert.equal(failedDashboard,true,'失败视图保留错误并移除报告修正入口');
 if(process.env.AUTO_MONITOR_UI_COVERAGE){await mkdir(process.env.AUTO_MONITOR_UI_COVERAGE,{recursive:true});await writeFile(path.join(process.env.AUTO_MONITOR_UI_COVERAGE,'runtime-before-reload-'+width+'.json'),JSON.stringify(await page.coverage.stopJSCoverage()));await page.coverage.startJSCoverage({resetOnNavigation:false});}
 const command=await api('/api/tasks',{name:'快捷运行验收',modules:[{name:'本地命令',program:'/bin/pwd',args:[],cwd:root}]});
 await page.reload();await page.getByRole('button',{name:'快捷运行验收',exact:true}).click();await page.keyboard.press('Control+Enter');
 await page.waitForFunction(async id=>(await fetch('/api/tasks').then(r=>r.json())).find(task=>task.id===id)?.status==='Succeeded',command.id);
 if(process.env.AUTO_MONITOR_UI_COVERAGE){await mkdir(process.env.AUTO_MONITOR_UI_COVERAGE,{recursive:true});await writeFile(path.join(process.env.AUTO_MONITOR_UI_COVERAGE,'runtime-'+width+'.json'),JSON.stringify(await page.coverage.stopJSCoverage()));}
 await page.reload();await page.getByRole('button',{name:'统一消息验收',exact:true}).click();await page.locator('.chat-question').filter({hasText:'first'}).waitFor();assert.deepEqual(errors,[]);
});
