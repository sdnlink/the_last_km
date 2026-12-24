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
 t.after(async()=>{try{if(page&&process.env.AUTO_MONITOR_UI_COVERAGE){await mkdir(process.env.AUTO_MONITOR_UI_COVERAGE,{recursive:true});await writeFile(path.join(process.env.AUTO_MONITOR_UI_COVERAGE,'chat-timeline-'+width+'-'+Date.now()+'.json'),JSON.stringify(await page.coverage.stopJSCoverage()));}}finally{await browser?.close();if(server.exitCode===null){const ended=new Promise(r=>server.once('exit',r));server.kill();await ended;}await rm(root,{recursive:true,force:true});}});
 const url=await new Promise((resolve,reject)=>{const timer=setTimeout(()=>reject(Error(stderr)),15000);server.on('error',reject);server.on('exit',code=>reject(Error(stderr+' exit '+code)));createInterface({input:server.stdout}).on('line',s=>{if(s.startsWith('Listening on ')){clearTimeout(timer);resolve(s.slice(13));}});});
 browser=await chromium.launch({executablePath:process.env.CHROME_BIN||'/usr/bin/google-chrome',headless:true,args:['--no-sandbox']});page=await browser.newPage({viewport:{width,height:850}});
 if(process.env.AUTO_MONITOR_UI_COVERAGE)await page.coverage.startJSCoverage({resetOnNavigation:false});
 page.on('console',msg=>console.log(msg.text()));await page.goto(url);return {page,url};
}

async function mount(page){
 await page.evaluate(async()=>{
  const {taskChatDialog}=await import('/supervision-ui.js'),{executionDashboard}=await import('/workspace-ui.js');
  document.body.replaceChildren();document.body.style.margin='12px';
  const task={id:'isolated-chat',kind:'agent',status:'Failed',modules:[],workflow:{phase:'execute',calls:1}};
  const d=executionDashboard(task);document.body.append(d.panel);d.panel.style.cssText='height:480px;width:100%;display:block';
  d.output(JSON.stringify({type:'item.completed',item:{type:'command_execution',id:'reference',command:'reference execution row',status:'completed',exit_code:0}}),'reference');
  const rows=[{id:'one',text:'检查步骤',created_at:1798036230,status:'ready',summary:'对话正文',steps:['原有处理步骤'],activities:[{id:'same',tool:'Shell',command:'echo <unsafe>',output:'输出\n'.repeat(160),status:'in_progress',exit_code:null},{id:'empty',tool:'exec',status:'completed',exit_code:0}]},{id:'old',text:'旧问题',summary:'旧正文',steps:['旧步骤'],status:'ready'}];
  const transport={serviceOperation:async()=>({}),taskOperation:async(id,action)=>action==='detail'?{workflow:{config:{reviewer:{}}}}:structuredClone({revision:'r',current_revision:'r',session:'s',busy:false,sessions:[],messages:rows})};
  const chat=taskChatDialog(task,transport,()=>{},()=>{});chat.openChat=()=>{};chat.workspaceHistory=d.panel.querySelector('.execution-feed');
  const area=document.createElement('section');area.className='task-chat-history-area';area.append(chat.history);d.panel.querySelector('.execution-conclusion-pane').append(area);document.body.append(chat);chat.setVisible(true);
  window.chatProbe={rows,chat,d,refresh:()=>chat.history.querySelector('[data-refresh]').click()};
 });await page.locator('.chat-tools details').first().waitFor();
}
for(const width of [1100,390])test('chat tools share timeline format, time and identity '+width,{timeout:30000},async t=>{
 const {page}=await setup(t,width);await mount(page);
 const result=await page.evaluate(async()=>{
  const {rows,chat,d,refresh}=window.chatProbe,wait=()=>new Promise(r=>setTimeout(r,100));
  const row=document.querySelector('.chat-tools .execution-event'),reference=document.querySelector('.execution-process .execution-event'),detail=row.querySelector('details'),time=row.querySelector('time');
  const styles=n=>{const s=getComputedStyle(n);return {font:s.fontSize,line:s.lineHeight,weight:s.fontWeight,padding:s.paddingTop,columns:s.gridTemplateColumns};};
  console.log('computed styles',JSON.stringify({row:styles(row),reference:styles(reference),summary:styles(row.querySelector('summary')),referenceSummary:styles(reference.querySelector('summary'))}));
  const comparable=JSON.stringify(styles(row))===JSON.stringify(styles(reference))&&JSON.stringify(styles(row.querySelector('summary')))===JSON.stringify(styles(reference.querySelector('summary')))&&getComputedStyle(time).fontSize===getComputedStyle(reference.querySelector('time')).fontSize;
  const noCard=getComputedStyle(detail).borderTopWidth==='0px'&&getComputedStyle(detail).borderRadius==='0px'&&getComputedStyle(detail).margin==='0px'&&getComputedStyle(detail).backgroundColor==='rgba(0, 0, 0, 0)';
  const semantics=row.getAttribute('role')==='listitem'&&row.parentElement.getAttribute('role')==='list'&&row.closest('section').getAttribute('aria-label')==='执行步骤';
  const initial=time.dateTime===new Date(1798036230*1000).toISOString()&&time.title==='对话开始时间'&&time.getAttribute('aria-label').includes('对话开始时间');
  const step=rows[0].activities[0],command=row.querySelector('[aria-label="命令或操作"]'),output=row.querySelector('[aria-label="执行输出"]');
  detail.open=true;output.scrollTop=80;output.focus();const oldPosition=output.scrollTop;
  step.status='failed';step.exit_code=2;step.output+='追加\n';refresh();await wait();
  const retained=row===document.querySelector('.chat-tools .execution-event')&&detail.open&&time===row.querySelector('time')&&output===row.querySelector('[aria-label="执行输出"]')&&document.activeElement===output&&output.scrollTop===oldPosition;
  const failed=row.querySelector('summary').textContent.startsWith('失败 · Shell')&&getComputedStyle(row.querySelector('summary')).color!==getComputedStyle(reference.querySelector('summary')).color&&output.textContent.endsWith('退出码：2');
  const sameTime=time.dateTime;refresh();await wait();const repeated=document.querySelectorAll('.chat-tools .execution-event').length===2&&time.dateTime===sameTime;
  const allStates=[];for(const [status,label]of [['completed','成功'],['interrupted','中断'],['unknown','状态未知'],['new-status','状态未知'],[undefined,'状态未知'],['in_progress','执行中']]){step.status=status;step.exit_code=null;refresh();await wait();allStates.push(row.querySelector('summary').textContent.startsWith(label));}
  step.command='长'.repeat(180)+'\n第二行<unsafe>';step.output='<unsafe>\n全文';step.exit_code=0;refresh();await wait();
  const full=command.textContent===step.command&&output.textContent===step.output+'\n退出码：0'&&row.querySelector('summary').textContent.endsWith('…')&&!row.querySelector('unsafe');
  step.command='首行\n第二行';refresh();await wait();const multiline=row.querySelector('summary').textContent.endsWith('首行…');
  const times=[];for(const value of [0,-1,1798036230,undefined,null,'1798036230',Infinity,NaN,1e20]){rows[0].created_at=value;refresh();await wait();const valid=typeof value==='number'&&Number.isFinite(new Date(value*1000).getTime());times.push(valid?time.dateTime===new Date(value*1000).toISOString():time.textContent==='时间未知'&&!time.hasAttribute('datetime'));}
  rows.push({id:'two',text:'其他问题',created_at:0,status:'ready',summary:'完成',activities:[{...step}]});refresh();await wait();const separate=document.querySelectorAll('.chat-tools .execution-event').length===3;
  const legacy=document.querySelector('[data-message-id="old"]');const old=legacy.querySelector('ol').textContent==='旧步骤'&&legacy.querySelector('.chat-answer').textContent==='旧正文'&&legacy.querySelector('.chat-tools [role=list]').children.length===0&&legacy.querySelector('.chat-tools').getBoundingClientRect().height===0;
  const empty=document.querySelectorAll('.chat-tools .execution-event')[1];const zero=empty.textContent.includes('退出码：0')&&empty.querySelector('[aria-label="命令或操作"]').hidden;
  step.command='';step.output='';step.exit_code=null;refresh();await wait();const hidden=command.hidden&&output.hidden;
  chat.setVisible(false);d.panel.disposeLogViews();return {comparable,noCard,semantics,initial,retained,failed,repeated,allStates:allStates.every(Boolean),full,multiline,times:times.every(Boolean),separate,old,zero,hidden};
 });console.log(width,result);for(const[name,value]of Object.entries(result))assert.equal(value,true,name);
});
for(const width of [1100,390])test('chat timeline details wheel, keyboard and paused updates '+width,{timeout:30000},async t=>{
 const {page}=await setup(t,width);await page.setViewportSize({width,height:650});await mount(page);
 await page.evaluate(()=>{const {d,rows,refresh}=window.chatProbe;d.panel.querySelector('.log-tail-follow').click();rows[0].activities[0].command='命令\n'.repeat(70);refresh();});await page.waitForTimeout(150);
 const detail=page.locator('.chat-tools details').first();await detail.locator('summary').click();const output=detail.getByLabel('执行输出',{exact:true}),command=detail.getByLabel('命令或操作',{exact:true});
 await output.scrollIntoViewIfNeeded();let b=await output.boundingBox();assert.ok(b.y>=0&&b.y+20<650);await page.mouse.move(b.x+20,b.y+20);await page.mouse.wheel(0,200);await page.waitForTimeout(120);const down=await output.evaluate(n=>n.scrollTop);assert.ok(down>0);await page.mouse.wheel(0,-100);await page.waitForTimeout(120);assert.ok(await output.evaluate(n=>n.scrollTop)<down);
 await detail.locator('summary').focus();await page.keyboard.press('Tab');assert.equal(await command.evaluate(n=>document.activeElement===n),true);await page.keyboard.press('PageDown');await page.waitForTimeout(150);assert.ok(await command.evaluate(n=>n.scrollTop)>0);await page.keyboard.press('Tab');assert.equal(await output.evaluate(n=>document.activeElement===n),true);await output.evaluate(n=>n.scrollTop=0);await page.keyboard.press('PageDown');await page.waitForTimeout(150);assert.ok(await output.evaluate(n=>n.scrollTop)>0);await page.keyboard.press('PageUp');await page.waitForTimeout(150);
 const feed=page.locator('.execution-feed');await feed.evaluate(n=>{const space=document.createElement('div');space.style.cssText='height:1100px;flex:none';n.append(space);});
 await output.evaluate(n=>n.scrollTop=n.scrollHeight);await output.scrollIntoViewIfNeeded();b=await output.boundingBox();await page.mouse.move(b.x+20,b.y+20);const bottom=await feed.evaluate(n=>n.scrollTop);for(let i=0;i<3;i++){await page.mouse.wheel(0,300);await page.waitForTimeout(120);}assert.ok(await feed.evaluate(n=>n.scrollTop)>bottom,'bottom hands scrolling to feed');
 await output.scrollIntoViewIfNeeded();await output.evaluate(n=>n.scrollTop=0);b=await output.boundingBox();await page.mouse.move(b.x+20,b.y+20);const top=await feed.evaluate(n=>n.scrollTop);for(let i=0;i<3;i++){await page.mouse.wheel(0,-200);await page.waitForTimeout(120);}assert.ok(await feed.evaluate(n=>n.scrollTop)<top,'top hands scrolling to feed');
 await feed.evaluate(n=>n.scrollTop=25);await page.waitForTimeout(100);const before=await feed.evaluate(n=>n.scrollTop);await page.evaluate(()=>{const p=window.chatProbe;p.rows[0].activities.push({id:'later',tool:'Shell',command:'later',output:'new',status:'completed',exit_code:0});p.refresh();});await page.waitForTimeout(180);assert.equal(await feed.evaluate(n=>n.scrollTop),before);assert.equal(await page.getByRole('button',{name:'执行记录：跟随最新'}).getAttribute('aria-pressed'),'false');
 assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth+1),true);
 await detail.evaluate(n=>n.open=false);await page.locator('.chat-tools .execution-event').first().scrollIntoViewIfNeeded();if(process.env.AUTO_MONITOR_UI_SCREENSHOTS){await mkdir(process.env.AUTO_MONITOR_UI_SCREENSHOTS,{recursive:true});await page.screenshot({path:path.join(process.env.AUTO_MONITOR_UI_SCREENSHOTS,'chat-timeline-'+width+'.png')});}
 await page.evaluate(()=>{const {chat,d}=window.chatProbe;chat.setVisible(false);d.panel.disposeLogViews();});
});
