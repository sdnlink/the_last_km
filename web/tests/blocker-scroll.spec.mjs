import test from 'node:test';
import assert from 'node:assert/strict';
import {spawn,execFileSync} from 'node:child_process';
import {createInterface} from 'node:readline';
import {mkdtemp,mkdir,writeFile,rm} from 'node:fs/promises';
import path from 'node:path';
const {chromium}=await import(process.env.PLAYWRIGHT_MODULE||'playwright');
async function setup(t,width=1100,height=850){
 const root=await mkdtemp('/tmp/am-blocker-test-'),project=path.join(root,'project');await mkdir(project);
 const git=(...a)=>execFileSync('git',['-C',project,...a],{stdio:'ignore'});git('init','-b','main');git('config','user.name','test');git('config','user.email','test@localhost');await writeFile(path.join(project,'README'),'test');git('add','.');git('commit','-m','测试准备');
 const server=spawn(process.env.AUTO_MONITOR_WEB_BIN||path.resolve('target/debug/auto-monitor-web'),['--bind','127.0.0.1:0','--data-dir',path.join(root,'data')]);let stderr='';server.stderr.on('data',v=>stderr+=v);
 const url=await new Promise((resolve,reject)=>{const timer=setTimeout(()=>reject(Error(stderr)),15000);server.on('error',reject);createInterface({input:server.stdout}).on('line',s=>{if(s.startsWith('Listening on ')){clearTimeout(timer);resolve(s.slice(13));}});});
 const api=async(route,body)=>{const r=await fetch(url+route,{method:'POST',headers:{origin:url,'content-type':'application/json'},body:JSON.stringify(body)});assert.ok(r.ok,await r.clone().text());const text=await r.text();return text?JSON.parse(text):null;};
 const role={program:'/bin/false',provider:'adapter',args:['{context}','{report}']};await api('/api/tasks',{name:'滚动独立验收',agent:{task_type:'documentation',cwd:project,requirement:'仅用于界面布局验证',worker:role,reviewer:role,max_agent_calls:1}});await api('/api/tasks/task-1/stop',{});
 const browser=await chromium.launch({executablePath:process.env.CHROME_BIN||'/usr/bin/google-chrome',headless:true,args:['--no-sandbox']});const page=await browser.newPage({viewport:{width,height}}),errors=[];page.on('pageerror',e=>errors.push(String(e)));
 if(process.env.AUTO_MONITOR_UI_COVERAGE)await page.coverage.startJSCoverage({resetOnNavigation:false});
 t.after(async()=>{if(process.env.AUTO_MONITOR_UI_COVERAGE){await mkdir(process.env.AUTO_MONITOR_UI_COVERAGE,{recursive:true});await writeFile(path.join(process.env.AUTO_MONITOR_UI_COVERAGE,'scroll-'+width+'-'+height+'-'+Date.now()+'.json'),JSON.stringify(await page.coverage.stopJSCoverage()));}await browser.close();if(server.exitCode===null){const ended=new Promise(r=>server.once('exit',r));server.kill();await ended;}await rm(root,{recursive:true,force:true});assert.deepEqual(errors,[]);});
 return {page,url,api};
}

test('shared follow ownership, delayed mounting, queued frames and disposal',{timeout:30000},async t=>{
 const {page,url}=await setup(t);await page.goto(url);
 const result=await page.evaluate(async()=>{
  const {followLatest}=await import('/log-ui.js');const {executionDashboard}=await import('/workspace-ui.js');
  const nativeRAF=window.requestAnimationFrame,nativeCancel=window.cancelAnimationFrame;let id=0;const frames=new Map();window.requestAnimationFrame=fn=>{frames.set(++id,fn);return id;};window.cancelAnimationFrame=id=>frames.delete(id);
  const flush=()=>{const rows=[...frames.values()];frames.clear();for(const fn of rows)fn();};
  const box=document.createElement('div');box.style.cssText='height:100px;overflow:auto';box.innerHTML='<div style="height:800px">output</div>';document.body.append(box);
  const changes=[];const own=followLatest(box,'默认',{nested:true,onChange:v=>changes.push(v)});document.body.append(own.button);own.refresh();flush();const initial=box.scrollTop>600;
  box.scrollTop=100;box.dispatchEvent(new Event('scroll'));const manual=own.button.getAttribute('aria-pressed')==='false';own.button.click();flush();
  const check=document.createElement('label');check.className='log-follow';check.innerHTML='<input type="checkbox">';box.append(check);const input=check.firstChild;input.checked=false;input.dispatchEvent(new Event('change',{bubbles:true}));box.scrollTop=0;box.dispatchEvent(new Event('scroll'));own.refresh();flush();const explicit=box.scrollTop===0&&own.button.getAttribute('aria-pressed')==='false';input.checked=true;input.dispatchEvent(new Event('change',{bubbles:true}));flush();const nested=box.scrollTop>600&&changes.includes(false)&&changes.includes(true);
  own.refresh();own.dispose();box.scrollTop=50;flush();box.append('after dispose');document.dispatchEvent(new Event('visibilitychange'));await Promise.resolve();flush();const disposed=box.scrollTop===50;
  const source=document.createElement('section');source.textContent='source';document.body.append(source);let current=true;const dynamic=followLatest(source,'动态',{scrollTarget:()=>current?box:null});dynamic.refresh();current=false;box.scrollTop=70;flush();const recheck=box.scrollTop===70;dynamic.dispose();
  const task={id:'test',kind:'agent',name:'test',status:'Failed',modules:[],workflow:{phase:'plan',calls:1,error:'test error'}};const {panel}=executionDashboard(task);panel.style.cssText='height:300px;width:500px';document.body.append(panel);
  const feed=panel.querySelector('.execution-feed'),pane=panel.querySelector('.execution-conclusion-pane');const raw=document.createElement('details');raw.className='execution-raw';raw.innerHTML='<div class="execution-raw-body"><label class="log-follow"><input type="checkbox" checked></label><pre>raw</pre></div>';panel.attachRaw(raw);
  // History is mounted after the followers were registered, as in the application.
  const history=document.createElement('section');history.className='task-chat-history-area';history.style.height='1200px';history.textContent='human reply';pane.append(history);
  const trigger=document.createElement('button'),header=document.createElement('header');header.append(trigger);document.body.append(header);panel.attachMenu(trigger,header);const menu=header.querySelector('[role=menu]');
   // Use the actual menu item semantics rather than depending on generated ids.
  const select=text=>{trigger.click();[...menu.querySelectorAll('[role=menuitemradio]')].find(n=>n.textContent===text).click();};
  panel.refreshLogViews();flush();const delayed=feed.scrollTop>900;
  select('执行过程');flush();const processButton=panel.querySelector('.log-tail-follow:not([hidden])');processButton.click();feed.scrollTop=90;feed.dispatchEvent(new Event('scroll'));
  for(const n of [pane,panel.querySelector('.execution-events'),raw.querySelector('pre')])n.append(document.createTextNode('new output'));
  history.append('new chat');await Promise.resolve();flush();const inactive=feed.scrollTop===90&&processButton.getAttribute('aria-pressed')==='false';
  select('执行结论'); // Queue the old active follower.
  select('执行过程'); // The new active follower is explicitly paused.
  feed.scrollTop=110;flush();const stale=feed.scrollTop===110;
  processButton.click();flush();const resumed=feed.scrollTop>900;
  select('执行结论');flush();feed.scrollTop=100;feed.dispatchEvent(new Event('scroll'));panel.querySelector('.execution-events').append('other source');history.append('chat while reading');await Promise.resolve();flush();const reversePause=feed.scrollTop===100&&panel.querySelector('.log-tail-follow:not([hidden])').getAttribute('aria-pressed')==='false';
  const other=document.createElement('div');other.style.cssText='height:30px;overflow:auto';other.innerHTML='<p style="height:500px">another task</p>';document.body.append(other);other.scrollTop=80;other.dispatchEvent(new Event('scroll'));flush();const isolated=feed.scrollTop===100;other.remove();
  select('原始日志与审查');flush();const rawButton=panel.querySelector('.log-tail-follow:not([hidden])');rawButton.click();const rawPaused=!raw.querySelector('input').checked;rawButton.click();flush();const rawResumed=raw.querySelector('input').checked;
  panel.refreshLogViews();panel.disposeLogViews();feed.scrollTop=40;flush();const panelDisposed=feed.scrollTop===40;
  panel.remove();header.remove();source.remove();box.remove();own.button.remove();window.requestAnimationFrame=nativeRAF;window.cancelAnimationFrame=nativeCancel;
  return {initial,manual,explicit,nested,disposed,recheck,delayed,inactive,stale,resumed,reversePause,isolated,rawPaused,rawResumed,panelDisposed};
 });for(const [name,value] of Object.entries(result))assert.equal(value,true,name);console.log('follow checks',result);
});

for(const [width,height] of [[1100,850],[390,650],[1100,560]])test('error visibility and real wheel in full task page '+width+'x'+height,{timeout:60000},async t=>{
 const {page,url}=await setup(t,width,height);let failed=true,historyCount=35;let failure='短错误：角色执行失败，请检查原始日志';
 // Only history/error responses are test data; all page entry points and DOM are the real application.
 await page.route('**/api/tasks',async route=>{if(route.request().method()!=='GET')return route.continue();const response=await route.fetch(),tasks=await response.json();for(const task of tasks){task.status=failed?'Failed':'Stopped';task.workflow.error=failure;task.workflow.deliveries=Array.from({length:historyCount},(_,i)=>({kind:'accepted',task_id:'TEST-'+i,commit:'a'.repeat(40),accepted_at:1766450000+i}));}await route.fulfill({response,json:tasks});});
 await page.goto(url);await page.getByRole('region',{name:'滚动独立验收',exact:true}).waitFor();await page.getByRole('tab',{name:'执行',exact:true}).click();await page.keyboard.press('Escape');await page.locator('.task-chat-history-area').waitFor({state:'attached'});
 const feed=page.locator('.execution-feed'),blocker=page.getByRole('region',{name:'阻塞原因',exact:true});
 const pause=async()=>{const b=page.locator('.log-tail-follow:not([hidden])');if(await b.getAttribute('aria-pressed')==='true')await b.click();};
 const tick=()=>page.waitForTimeout(180);await pause();await feed.evaluate(n=>n.scrollTop=0);await tick();
 const short=await blocker.evaluate(n=>({h:n.clientHeight,sh:n.scrollHeight,shrink:getComputedStyle(n).flexShrink}));assert.ok(short.h>45,JSON.stringify(short));assert.equal(short.shrink,'0');if(width>600)assert.ok(short.sh<=short.h+1);else assert.ok(short.sh>=short.h);await blocker.getByRole('button',{name:'查看原始日志',exact:true}).waitFor();
 const wheel=async(selector,dy)=>{
  const point=await page.locator(selector).evaluate(n=>{const b=n.getBoundingClientRect(),f=n.closest('.execution-feed').getBoundingClientRect(),left=Math.max(b.left,f.left,0),right=Math.min(b.right,f.right,innerWidth),top=Math.max(b.top,f.top,0),bottom=Math.min(b.bottom,f.bottom,innerHeight);if(right-left<3||bottom-top<3)throw Error('wheel target outside viewport '+n.className);const x=(left+right)/2,y=(top+bottom)/2,hit=document.elementFromPoint(x,y);if(!n.contains(hit))throw Error('wheel hit another element '+hit?.className);return {x,y};});
  const before=await feed.evaluate(n=>n.scrollTop);await page.mouse.move(point.x,point.y);await page.mouse.wheel(0,dy);await tick();const after=await feed.evaluate(n=>n.scrollTop);return {before,after};
 };
 // Conclusion, human reply, events and raw log all hand wheel gestures to the same feed.
 let d=await wheel('.execution-conclusions',180);assert.ok(d.after>d.before,JSON.stringify(d));let u=await wheel('.execution-conclusions',-120);assert.ok(u.after<u.before,JSON.stringify(u));
 await page.locator('.task-chat-history-area').evaluate(n=>{for(let i=0;i<20;i++){const p=document.createElement('p');p.className='test-human';p.textContent='人工问题及助手回复 '+i;n.append(p);}});await pause();await page.locator('.test-human').nth(8).scrollIntoViewIfNeeded();d=await wheel('.task-chat-history-area',100);assert.ok(d.after>d.before);u=await wheel('.task-chat-history-area',-100);assert.ok(u.after<u.before);
 const select=async label=>{await page.getByRole('tab',{name:'执行',exact:true}).click();await page.getByRole('menuitemradio',{name:label,exact:true}).click();await tick();await pause();};
 await select('执行过程');await page.locator('.execution-events').evaluate(n=>{for(let i=0;i<25;i++){const p=document.createElement('li');p.textContent='过程输出 '+i;p.style.padding='12px';n.append(p);}});await page.locator('.execution-events>li').nth(10).scrollIntoViewIfNeeded();d=await wheel('.execution-events',100);assert.ok(d.after>d.before);u=await wheel('.execution-events',-100);assert.ok(u.after<u.before);
 await select('原始日志与审查');await page.locator('.execution-raw-body').evaluate(n=>{const p=document.createElement('pre');p.className='test-raw';p.textContent=Array.from({length:90},(_,i)=>'原始日志 '+i).join('\n');n.append(p);});await page.locator('.test-raw').scrollIntoViewIfNeeded();d=await wheel('.execution-raw-body',100);assert.ok(d.after>d.before);u=await wheel('.execution-raw-body',-100);assert.ok(u.after<u.before);
 const inner=await page.locator('.execution-raw-body').evaluate(n=>({position:getComputedStyle(n).position,overflow:getComputedStyle(n).overflow,h:n.clientHeight}));assert.equal(inner.position,'static');assert.equal(inner.overflow,'visible');assert.ok(inner.h>240);
 await select('执行结论');failure='长错误：'+('完整错误原因、原始输出及恢复条件。'.repeat(120));await page.waitForFunction(()=>document.querySelector('.execution-blocker p')?.textContent.startsWith('长错误：'));await feed.evaluate(n=>n.scrollTop=0);await tick();
 const long=await blocker.evaluate(n=>({h:n.clientHeight,sh:n.scrollHeight}));assert.ok(long.h>45&&long.sh>long.h,JSON.stringify(long));await wheel('.execution-blocker',80);assert.ok(await blocker.evaluate(n=>n.scrollTop)>0);assert.equal(await feed.evaluate(n=>n.scrollTop),0);assert.equal(await page.locator('.log-tail-follow:not([hidden])').getAttribute('aria-pressed'),'false');
 await blocker.evaluate(n=>n.scrollTop=n.scrollHeight);await page.waitForTimeout(700);await page.mouse.move(5,5);await page.waitForTimeout(400);d=await wheel('.execution-blocker',90);if(d.after===d.before)d=await wheel('.execution-blocker',90);assert.ok(d.after>d.before,'error bottom must hand wheel to feed '+JSON.stringify(d));
 // Keep the error partly visible while the parent can still move upwards.
 await feed.evaluate(n=>n.scrollTop=30);await blocker.evaluate(n=>n.scrollTop=0);await tick();u=await wheel('.execution-blocker',-90);assert.ok(u.after<u.before,'error top must hand wheel up '+JSON.stringify(u));
 const logButton=blocker.getByRole('button',{name:'查看原始日志',exact:true});await logButton.focus();assert.equal(await logButton.evaluate(n=>document.activeElement===n),true);const keyBefore=await blocker.evaluate(n=>n.scrollTop);assert.ok(keyBefore>0);await page.keyboard.press('PageUp');await tick();assert.ok(await blocker.evaluate(n=>n.scrollTop)<keyBefore,'focused log button lets PageUp scroll long error');await blocker.getByRole('button',{name:'查看原始日志',exact:true}).click();await page.waitForFunction(()=>document.querySelector('.execution-raw')?.hidden===false);assert.equal(await page.locator('.execution-raw').evaluate(n=>n===document.activeElement),true);
 await select('执行结论');await feed.evaluate(n=>n.scrollTop=180);await tick();const position=await feed.evaluate(n=>n.scrollTop);const input=page.locator('[data-chat-form] textarea');await input.fill('当前草稿');await tick();assert.equal(await input.inputValue(),'当前草稿');assert.ok(Math.abs(await feed.evaluate(n=>n.scrollTop)-position)<2);await page.getByRole('tab',{name:'需求',exact:true}).click();await page.getByRole('tab',{name:'执行',exact:true}).click();await page.keyboard.press('Escape');await tick();assert.equal(await input.inputValue(),'当前草稿');assert.ok(Math.abs(await feed.evaluate(n=>n.scrollTop)-position)<2,'same task retains reading position');
 assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),true);assert.equal(await page.evaluate(()=>document.scrollingElement.scrollTop),0);
 const errorText=await blocker.textContent();assert.ok(errorText.includes(failure));assert.equal(await input.isEnabled(),true);
 failed=false;await blocker.waitFor({state:'hidden'});assert.equal(await input.inputValue(),'当前草稿');failed=true;await blocker.waitFor();assert.ok((await blocker.textContent()).includes(failure));
 // Reload retains the task/error/history; the existing composer draft is session-local.
 await page.reload();await page.getByRole('region',{name:'滚动独立验收',exact:true}).waitFor();await page.getByRole('tab',{name:'执行',exact:true}).click();await page.keyboard.press('Escape');await blocker.waitFor();assert.ok((await blocker.textContent()).includes(failure));
 if(process.env.AUTO_MONITOR_UI_SCREENSHOTS){await mkdir(process.env.AUTO_MONITOR_UI_SCREENSHOTS,{recursive:true});await feed.evaluate(n=>n.scrollTop=0);await page.screenshot({path:path.join(process.env.AUTO_MONITOR_UI_SCREENSHOTS,'scroll-'+width+'.png')});}
 console.log('layout checks',{width,height,short,long,raw:inner});
});

test('command task keeps the existing grid and inner wheel areas',{timeout:30000},async t=>{
 const {page,url,api}=await setup(t);await api('/api/tasks',{name:'非共享命令检查',modules:[{name:'输出',program:process.execPath,args:['-e',"for(let i=0;i<60;i++){console.log(JSON.stringify({action:'submit',summary:'结论 '+i}));console.log('过程 '+i)}"],cwd:'/tmp'}]});
 await page.goto(url);await page.getByRole('button',{name:'非共享命令检查',exact:true}).click();await page.keyboard.press('Control+Enter');await page.waitForFunction(async()=>{const tasks=await fetch('/api/tasks').then(r=>r.json());return tasks.some(t=>t.name==='非共享命令检查'&&t.status==='Succeeded');});
 await page.getByRole('tab',{name:'执行',exact:true}).click();await page.keyboard.press('Escape');assert.equal(await page.locator('.execution-feed').evaluate(n=>getComputedStyle(n).display),'grid');assert.equal(await page.locator('.task-chat-history-area').count(),0);
 for(const [label,selector] of [['执行结论','.execution-conclusions'],['执行过程','.execution-events'],['原始日志与审查','.execution-raw-body']]){
  await page.getByRole('tab',{name:'执行',exact:true}).click();await page.getByRole('menuitemradio',{name:label,exact:true}).click();await page.waitForTimeout(120);
  const n=page.locator(selector);await n.evaluate(n=>n.scrollTop=0);await page.waitForTimeout(100);const b=await n.boundingBox();assert.ok(b&&b.height>100);await page.mouse.move(b.x+b.width/2,b.y+b.height/2);await page.mouse.wheel(0,180);await page.waitForTimeout(150);const down=await n.evaluate(n=>n.scrollTop);assert.ok(down>0,label);await page.mouse.wheel(0,-180);await page.waitForTimeout(150);assert.ok(await n.evaluate(n=>n.scrollTop)<down,label+' up');
 }
});
