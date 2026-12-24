import test from 'node:test';
import assert from 'node:assert/strict';
import {spawn} from 'node:child_process';
import {createInterface} from 'node:readline';
import {mkdtemp,mkdir,writeFile,rm} from 'node:fs/promises';
import path from 'node:path';
const {chromium}=await import(process.env.PLAYWRIGHT_MODULE||'playwright');
async function setup(t,width=1100){
 const root=await mkdtemp('/tmp/am-unified-test-');let browser,page;
 const server=spawn(process.env.AUTO_MONITOR_WEB_BIN||path.resolve('target/debug/auto-monitor-web'),['--bind','127.0.0.1:0','--data-dir',root]);let stderr='';server.stderr.on('data',v=>stderr+=v);
 t.after(async()=>{try{if(page&&process.env.AUTO_MONITOR_UI_COVERAGE){await mkdir(process.env.AUTO_MONITOR_UI_COVERAGE,{recursive:true});await writeFile(path.join(process.env.AUTO_MONITOR_UI_COVERAGE,'unified-'+width+'-'+Date.now()+'.json'),JSON.stringify(await page.coverage.stopJSCoverage()));}}finally{await browser?.close();if(server.exitCode===null){const ended=new Promise(r=>server.once('exit',r));server.kill();await ended;}await rm(root,{recursive:true,force:true});}});
 const url=await new Promise((resolve,reject)=>{const timer=setTimeout(()=>reject(Error(stderr)),15000);server.on('error',reject);server.on('exit',code=>reject(Error(stderr+' exit '+code)));createInterface({input:server.stdout}).on('line',s=>{if(s.startsWith('Listening on ')){clearTimeout(timer);resolve(s.slice(13));}});});
 browser=await chromium.launch({executablePath:process.env.CHROME_BIN||'/usr/bin/google-chrome',headless:true,args:['--no-sandbox']});page=await browser.newPage({viewport:{width,height:850}});
 if(process.env.AUTO_MONITOR_UI_COVERAGE)await page.coverage.startJSCoverage({resetOnNavigation:false});
 page.on('console',msg=>console.log(msg.text()));await page.goto(url);return {page,url};
}
for(const width of [1100,390])test('unified steps, tail error and one follower '+width,{timeout:30000},async t=>{
 const {page}=await setup(t,width);
 const result=await page.evaluate(async()=>{
  const {executionDashboard}=await import('/workspace-ui.js');const pause=()=>new Promise(r=>setTimeout(r,80));
  document.body.replaceChildren();
  const task={id:'probe',name:'测试',kind:'agent',status:'Running',modules:[],workflow:{phase:'execute',calls:1,assignment:{id:'T1'},error:''}};
  const dashboard=executionDashboard(task),panel=dashboard.panel;panel.style.cssText='height:400px;width:100%;display:block';document.body.append(panel);
  const raw=document.createElement('section');raw.className='execution-raw';raw.innerHTML='<div class="execution-raw-body"><pre>完整日志</pre></div>';panel.attachRaw(raw);
  const feed=panel.querySelector('.execution-feed'),events=panel.querySelector('.execution-events'),follow=panel.querySelector('.log-tail-follow');
  dashboard.output(Array.from({length:100},(_,i)=>'步骤 '+i).join('\n'));await pause();
  const bounded=events.children.length===81&&events.lastElementChild.classList.contains('execution-error-item');
  const failed={...task,status:'Failed',workflow:{...task.workflow,error:'HTTP 503 request-id: test-error',recovery_wait:{condition:'恢复连接后重试'}}};dashboard.update(failed);await pause();
  const blocker=panel.querySelector('.execution-blocker');const tail=events.lastElementChild.contains(blocker)&&!blocker.hidden&&blocker.textContent.includes('test-error')&&blocker.textContent.includes('恢复连接后重试');
  const count=events.children.length;dashboard.update(failed);const stable=events.children.length===count;
  follow.click();feed.scrollTop=70;const before=feed.scrollTop;dashboard.output('新步骤\n');dashboard.update({...failed,workflow:{...failed.workflow,error:'第二次错误'}});await pause();const paused=feed.scrollTop===before&&follow.getAttribute('aria-pressed')==='false';
  const samePage=raw.getBoundingClientRect().height>0&&!raw.querySelector('summary')&&!panel.querySelector('.execution-process').hidden&&!panel.textContent.includes('查看完整输出');
  dashboard.update({...failed,workflow:{...failed.workflow,error:'长错误'.repeat(2000)}});await pause();const long=blocker.scrollHeight>blocker.clientHeight;blocker.scrollTop=70;const innerScroll=blocker.scrollTop>0;
  follow.click();await pause();const resumed=feed.scrollTop+feed.clientHeight>=feed.scrollHeight-2;
  dashboard.update(task);const restored=blocker.hidden&&events.lastElementChild.hidden;
  dashboard.update({...task,status:'Interrupted',workflow:{...task.workflow,error:''}});const fallback=blocker.textContent.includes('请查看原始日志');
  dashboard.update({...task,status:'Stopped',workflow:{...task.workflow,execution_blocker:{phase:'execute',task_id:'T1',reason:'browser missing',wait_condition:'打开浏览器'}}});const browser=!panel.querySelector('.execution-open-browser').hidden;
  dashboard.output(JSON.stringify({item:{type:'agent_message',text:'普通助手步骤'}}));dashboard.output(JSON.stringify({item:{type:'command_execution',command:'probe',status:'failed',exit_code:2,aggregated_output:'stderr full error'}}));
  const command=events.textContent.includes('stderr full error')&&events.textContent.includes('退出码：2');
  dashboard.output(JSON.stringify({type:'auto_monitor.conclusion',call:2,at:100,action:'accept',summary:'Reviewer 接收'}));const conclusion=events.textContent.includes('Reviewer 接收');
  dashboard.update({...task,status:'Succeeded'});const success=events.textContent.includes('任务已完成');
  const unique=panel.querySelectorAll('.log-tail-follow').length===1&&!panel.attachMenu;
  const geometry=getComputedStyle(feed).overflowY==='auto'&&getComputedStyle(feed).display==='flex';
  panel.refreshLogViews();panel.disposeLogViews();feed.scrollTop=50;await pause();const disposed=feed.scrollTop===50;
  return {bounded,tail,stable,paused,samePage,long,innerScroll,resumed,restored,fallback,browser,command,conclusion,success,unique,geometry,disposed};
 });console.log(width,result);for(const [name,value] of Object.entries(result))assert.equal(value,true,name);
});
test('single composer, persistent stop errors and draft concurrency',{timeout:30000},async t=>{
 const {page}=await setup(t);
 const result=await page.evaluate(async()=>{
  const {taskChatDialog}=await import('/supervision-ui.js');const {executionDashboard}=await import('/workspace-ui.js');const pause=ms=>new Promise(r=>setTimeout(r,ms));
  document.body.replaceChildren();let busy=false,readOnly=false,revision='r',failStop=false,failSend=false,session='s',sends=0,cancels=0,stops=0;const rows=[];
  const snapshot=()=>({revision,current_revision:revision,session,read_only:readOnly,can_continue:false,busy,sessions:[{id:'s',title:'当前'},{id:'old',title:'历史'}],messages:structuredClone(rows)});
  const transport={serviceOperation:async()=>({}),taskOperation:async(id,action,payload)=>{
   if(action==='detail')return {workflow:{config:{reviewer:{}}}};
   if(action==='stop'){stops++;await pause(25);if(failStop)throw Error('stop HTTP 503 original');return {};}
   if(payload.action==='cancel'){cancels++;await pause(25);if(failStop)throw Error('cancel HTTP 500 original');busy=false;}
   if(payload.action==='send'){sends++;await pause(100);if(failSend)throw Error('send original error');busy=true;rows.push({id:payload.id,text:payload.text,status:'analyzing',live_output:'执行中'});}
   if(payload.action==='get'&&payload.session)session=payload.session;
   return snapshot();
  }};
  const task={id:'probe',name:'测试',kind:'agent',status:'Running',modules:[],workflow:{phase:'execute',calls:1}};
  const dash=executionDashboard(task);dash.panel.style.cssText='height:400px;width:600px;display:block';document.body.append(dash.panel);
  const feed=dash.panel.querySelector('.execution-feed'),area=document.createElement('section');area.style.minHeight='1000px';dash.panel.querySelector('.execution-conclusion-pane').append(area);
  const dialog=taskChatDialog(task,transport,()=>{},()=>{});dialog.workspaceHistory=feed;dialog.openChat=()=>{};area.append(dialog.history);document.body.append(dialog);dialog.setVisible(true);await pause(80);
  const input=dialog.querySelector('textarea'),button=dialog.querySelector('.chat-composer-actions button'),form=dialog.querySelector('form'),error=dialog.history.querySelector('[data-error]'),refresh=dialog.history.querySelector('[data-refresh]');const fill=value=>{input.value=value;input.dispatchEvent(new Event('input'));};
  const one=dialog.querySelectorAll('.chat-composer-actions button').length===1&&!dialog.querySelector('[data-cancel]');const running=button.className==='chat-stop'&&button.type==='button'&&!button.disabled;
  failStop=true;button.click();button.click();await pause(100);const taskStopError=stops===1&&!error.hidden&&error.textContent.includes('stop HTTP 503')&&!button.disabled;
  fill('第一条');const green=button.className==='chat-send'&&button.type==='submit'&&!button.disabled;button.click();await pause(20);fill('后来输入的草稿');await pause(130);const concurrent=input.value==='后来输入的草稿'&&sends===1;
  fill('');button.click();await pause(100);const cancelError=cancels===1&&!error.hidden&&error.textContent.includes('cancel HTTP 500');
  failStop=false;button.click();await pause(100);const retry=cancels===2&&error.hidden&&!button.disabled;
  revision='';readOnly=true;refresh.click();await pause(80);const independentStop=button.type==='button'&&!button.disabled;button.click();await pause(80);
  dialog.update({...task,status:'Failed'});const idle=button.type==='submit'&&button.disabled;
  revision='r';readOnly=false;refresh.click();await pause(80);fill('失败的草稿');failSend=true;form.requestSubmit();await pause(150);const sendError=input.value==='失败的草稿'&&!error.hidden&&error.textContent.includes('send original error');
  failSend=false;button.click();await pause(150);const sent=input.value===''&&button.type==='button'&&button.className==='chat-stop';fill('运行中继续输入');const canSend=!button.disabled&&button.className==='chat-send';
  fill('');busy=false;refresh.click();await pause(80);const select=dialog.history.querySelector('.chat-sessions select'),follow=dash.panel.querySelector('.log-tail-follow');
  follow.click();feed.scrollTop=100;select.value='old';select.dispatchEvent(new Event('change'));await pause(100);if(follow.getAttribute('aria-pressed')==='false')follow.click();await pause(80);select.value='s';select.dispatchEvent(new Event('change'));await pause(120);const restoredPosition=Math.abs(feed.scrollTop-100)<2,anchor=area.getBoundingClientRect().top;dash.output('恢复会话后的新输出');await pause(120);const reading=restoredPosition&&follow.getAttribute('aria-pressed')==='false'&&Math.abs(area.getBoundingClientRect().top-anchor)<2;
  dialog.setVisible(false);follow.click();dash.output('隐藏期间追加');dialog.setVisible(true);await pause(120);const visibleRestore=follow.getAttribute('aria-pressed')==='false';const visiblePosition=feed.scrollTop;dash.output('显示后追加');await pause(100);const visibleStable=Math.abs(feed.scrollTop-visiblePosition)<2&&follow.getAttribute('aria-pressed')==='false';dialog.setVisible(false);dash.panel.disposeLogViews();return {one,running,taskStopError,green,concurrent,cancelError,retry,independentStop,idle,sendError,sent,canSend,reading,visibleRestore,visibleStable};
 });console.log(result);for(const [name,value] of Object.entries(result))assert.equal(value,true,name);
});
for(const width of [1100,390])test('failed chat keeps evidence and composer without retry buttons '+width,{timeout:30000},async t=>{
 const {page}=await setup(t,width);
 const result=await page.evaluate(async()=>{
  const {taskChatDialog}=await import('/supervision-ui.js'),{executionDashboard}=await import('/workspace-ui.js');
  document.body.replaceChildren();const rows=[{id:'failed',text:'原问题',status:'failed',live_output:'已经检查项目，保留执行过程',error:'角色执行失败：signal: 9 (SIGKILL); stop requested'},{id:'overflow',text:'检查上下文',status:'failed',error:'input_too_large'}];let sends=0;
  const task={id:'failed-chat',kind:'agent',status:'Stopped',modules:[],workflow:{phase:'execute',calls:1}};
  const transport={serviceOperation:async()=>({}),taskOperation:async(id,action,payload)=>{if(action==='detail')return {workflow:{config:{reviewer:{}}}};if(payload.action==='send'){sends++;rows.push({id:payload.id,text:payload.text,status:'ready',summary:'手动发送成功'});}return structuredClone({revision:'r',current_revision:'r',session:'s',busy:false,sessions:[],messages:rows});}};
  const dashboard=executionDashboard(task),chat=taskChatDialog(task,transport,()=>{},()=>{});dashboard.panel.style.cssText='height:480px;width:100%;display:block';document.body.append(dashboard.panel,chat);chat.workspaceHistory=dashboard.panel.querySelector('.execution-feed');dashboard.panel.querySelector('.execution-conclusion-pane').append(chat.history);chat.openChat=()=>{};chat.setVisible(true);
  const pause=()=>new Promise(r=>setTimeout(r,120));await pause();
  const evidence=chat.history.textContent.includes('已经检查项目，保留执行过程')&&chat.history.textContent.includes('SIGKILL')&&chat.history.textContent.includes('上下文超限');
  const removed=!chat.history.textContent.includes('重试此问题')&&[...chat.history.querySelectorAll('button')].every(button=>!['重试此问题','压缩上下文后重试'].includes(button.textContent));
  const input=chat.querySelector('textarea');input.value='保留中的新指令';input.dispatchEvent(new Event('input',{bubbles:true}));chat.history.querySelector('[data-refresh]').click();await pause();const draft=input.value==='保留中的新指令'&&sends===0;
  chat.querySelector('form').requestSubmit();await pause();const manual=sends===1&&chat.history.textContent.includes('手动发送成功');
  chat.setVisible(false);dashboard.panel.disposeLogViews();return {evidence,removed,draft,manual};
 });for(const [name,value]of Object.entries(result))assert.equal(value,true,name);
});
for(const width of [1100,390])test('actual task navigation retains a single execution page '+width,{timeout:30000},async t=>{
 const {page,url}=await setup(t,width);
 const r=await fetch(url+'/api/tasks',{method:'POST',headers:{origin:url,'content-type':'application/json'},body:JSON.stringify({name:'统一执行验收',modules:[{name:'命令',program:'/bin/echo',args:['实际输出'],cwd:'/tmp'}]})});assert.ok(r.ok,await r.text());
 await page.getByRole('button',{name:'统一执行验收',exact:true}).click();
 const tabs=page.getByRole('tablist',{name:'任务工作区'});await tabs.getByRole('tab',{name:'执行',exact:true}).click();
 assert.equal(await page.getByRole('menuitemradio',{name:/执行过程|执行结论|原始日志与审查/}).count(),0);
 assert.equal(await page.locator('.execution-dashboard .log-tail-follow').count(),1);
 const raw=page.getByRole('region',{name:'执行输出',exact:true});await raw.waitFor();assert.equal(await raw.locator(':scope>summary').count(),0);assert.equal(await page.getByText('查看完整输出',{exact:true}).count(),0);
 await page.keyboard.press('Control+Enter');await page.locator('.execution-raw .stdout').getByText('实际输出',{exact:true}).waitFor();
 await tabs.getByRole('tab',{name:'交付',exact:true}).click();await tabs.getByRole('tab',{name:'执行',exact:true}).click();
 await tabs.getByRole('tab',{name:'执行',exact:true}).focus();await page.keyboard.press('ArrowRight');await page.keyboard.press('Home');await page.keyboard.press('End');await page.keyboard.press('ArrowDown');await page.keyboard.press('Escape');await tabs.getByRole('tab',{name:'执行',exact:true}).click();
 assert.equal(await page.locator('.execution-feed').isVisible(),true);
 await page.reload();await page.locator('.execution-raw .stdout').getByText('实际输出',{exact:true}).waitFor();assert.equal(await page.getByText('查看完整输出',{exact:true}).count(),0);
 assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth+1),true);
 if(process.env.AUTO_MONITOR_UI_SCREENSHOTS){await mkdir(process.env.AUTO_MONITOR_UI_SCREENSHOTS,{recursive:true});await page.screenshot({path:path.join(process.env.AUTO_MONITOR_UI_SCREENSHOTS,'unified-'+width+'.png')});}
});
for(const width of [1100,390])test('real wheel and keyboard in unified feed '+width,{timeout:30000},async t=>{
 const {page}=await setup(t,width);await page.setViewportSize({width,height:560});
 await page.evaluate(async()=>{const {executionDashboard}=await import('/workspace-ui.js');document.body.replaceChildren();const task={id:'wheel',kind:'agent',status:'Failed',modules:[],workflow:{phase:'execute',calls:1,error:'错误\n'.repeat(120)}};const d=executionDashboard(task);d.panel.style.cssText='height:500px;width:100%;display:block';document.body.append(d.panel);d.output(Array.from({length:60},(_,i)=>'步骤 '+i).join('\n'));const raw=document.createElement('section');raw.className='execution-raw';raw.innerHTML='<div class="execution-raw-body"><pre>'+('完整输出\n'.repeat(100))+'</pre></div>';d.panel.attachRaw(raw);window.wheelDashboard=d;});
 await page.waitForTimeout(100);const feed=page.locator('.execution-feed'),follow=page.getByRole('button',{name:'执行记录：跟随最新'});await follow.click();await feed.evaluate(n=>n.scrollTop=0);
 const box=await feed.boundingBox();await page.mouse.move(box.x+box.width/2,box.y+100);await page.mouse.wheel(0,650);await page.waitForTimeout(100);const down=await feed.evaluate(n=>n.scrollTop);assert.ok(down>0);await page.mouse.wheel(0,-650);await page.waitForTimeout(100);assert.ok(await feed.evaluate(n=>n.scrollTop)<down);
 const blocker=page.getByRole('region',{name:'阻塞原因'});await blocker.scrollIntoViewIfNeeded();await blocker.evaluate(n=>n.scrollTop=0);const errorBox=await blocker.boundingBox();const y=Math.max(box.y+2,errorBox.y+10);assert.ok(y<box.y+box.height);await page.mouse.move(errorBox.x+50,y);await page.mouse.wheel(0,220);await page.waitForTimeout(100);const errorDown=await blocker.evaluate(n=>n.scrollTop);assert.ok(errorDown>0);await page.mouse.wheel(0,-220);await page.waitForTimeout(100);assert.ok(await blocker.evaluate(n=>n.scrollTop)<errorDown);
 const raw=page.locator('.execution-raw');assert.equal(await blocker.getByRole('button',{name:'查看完整输出',exact:true}).count(),0);await raw.focus();assert.equal(await raw.evaluate(n=>n===document.activeElement),true);await page.keyboard.press('PageDown');await page.waitForTimeout(180);const position=await feed.evaluate(n=>n.scrollTop);assert.ok(position>down);await page.keyboard.press('PageUp');await page.waitForTimeout(180);assert.ok(await feed.evaluate(n=>n.scrollTop)<position);await page.evaluate(()=>window.wheelDashboard.panel.disposeLogViews());
});
