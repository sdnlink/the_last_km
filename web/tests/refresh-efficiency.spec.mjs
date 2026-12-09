import {openExecutionView} from './form-options.mjs';
// Real subprocesses and disk logs: assert network reads and DOM work, rather
// than relying on timer implementation details or CPU thresholds in CI.
import test from 'node:test';
import assert from 'node:assert/strict';
import {spawn} from 'node:child_process';
import {createInterface} from 'node:readline';
import {mkdtemp,mkdir,writeFile,rm} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import path from 'node:path';
const {chromium}=await import(process.env.PLAYWRIGHT_MODULE||'playwright');

async function fixture(t,{memory=false}={}){
 const root=await mkdtemp(path.join(tmpdir(),'refresh-efficiency-')),project=path.join(root,'project');await mkdir(project);
 const args=['--bind','127.0.0.1:0'];
 if(memory){
  const taskFile=path.join(root,'task.json'),config=path.join(root,'commands.json');
  await writeFile(taskFile,JSON.stringify({id:'memory',name:'内存日志任务',status:'Pending',modules:[{id:'logs',name:'内存日志',status:'Pending'}]}));
  await writeFile(config,JSON.stringify([{task_id:'memory',module_id:'logs',program:process.execPath,args:['-e',"console.log('内存输出开始');const fs=require('node:fs'),timer=setInterval(()=>{if(fs.existsSync('finish')){clearInterval(timer);console.log('内存输出结束');console.error('内存错误流');}},100)"],cwd:project}]));
  args.push('--task-file',taskFile,'--module-config',config);
 }else args.push('--data-dir',path.join(root,'data'));
 const server=spawn(process.env.AUTO_MONITOR_WEB_BIN||path.resolve('target/debug/auto-monitor-web'),args,{stdio:['ignore','pipe','pipe']});let stderr='';server.stderr.on('data',b=>stderr+=b);
 t.after(async()=>{if(server.exitCode===null){const ended=new Promise(resolve=>server.once('exit',resolve));server.kill();await ended;}await rm(root,{recursive:true,force:true});});
 const url=await new Promise((resolve,reject)=>{const timer=setTimeout(()=>reject(Error(stderr)),15000);server.on('error',reject);createInterface({input:server.stdout}).on('line',line=>{if(line.startsWith('Listening on ')){clearTimeout(timer);resolve(line.slice(13));}});});
 const api=async(route,payload)=>{const response=await fetch(url+route,payload===undefined?{}:{method:'POST',headers:{'content-type':'application/json',origin:url},body:JSON.stringify(payload)});if(!response.ok)throw Error(await response.text());return response.json();};
 const create=async(name,script)=>api('/api/tasks',{name,modules:[{name:'真实日志',program:process.execPath,args:['-e',script],cwd:project}]});
 const browser=await chromium.launch({executablePath:process.env.CHROME_BIN||'/usr/bin/google-chrome',headless:true,args:['--no-sandbox']});t.after(()=>browser.close());
 const page=await browser.newPage(),errors=[],requests=[];page.setDefaultTimeout(15000);page.on('pageerror',error=>errors.push(String(error)));page.on('request',request=>{const pathname=new URL(request.url()).pathname;if(pathname==='/api/tasks'||pathname.endsWith('/logs'))requests.push(pathname);});
 t.after(()=>assert.deepEqual(errors,[]));
 return {page,api,create,url,project,requests};
}
const observe=page=>page.evaluate(()=>{window.mutations=0;window.taskNode=document.querySelector('#task-detail>.task-page');window.watched=new MutationObserver(rows=>window.mutations+=rows.length);window.watched.observe(window.taskNode,{subtree:true,childList:true,attributes:true,characterData:true});});

test('finished tasks reuse cached logs and do not redraw unchanged snapshots',{timeout:60000},async t=>{
 const {page,create,url,requests}=await fixture(t);
 await create('完成后静置',"console.log('最终输出');console.error('最终错误流')");
 await page.goto(url);await page.getByRole('button',{name:'运行任务',exact:true}).click();
 await page.waitForFunction(()=>document.querySelector('.task-status')?.dataset.state==='Succeeded');
 await page.waitForFunction(()=>document.querySelector('.stdout')?.textContent.includes('最终输出')&&document.querySelector('.stderr')?.textContent.includes('最终错误流'));
 await page.waitForTimeout(500);requests.length=0;await observe(page);
 await page.waitForTimeout(11500);
 assert.ok(requests.filter(value=>value==='/api/tasks').length<=2,JSON.stringify(requests));
 assert.ok(requests.includes('/api/tasks'),'idle fallback still detects external changes');
 assert.equal(requests.filter(value=>value.endsWith('/logs')).length,0);
 assert.equal(await page.evaluate(()=>window.mutations),0,'no task DOM mutations while completed');
});

test('hidden tasks update only their list status, then hydrate once on selection',{timeout:60000},async t=>{
 const {page,api,create,url,project,requests}=await fixture(t);
 await create('后台任务',"const fs=require('node:fs');console.log('开始');const timer=setInterval(()=>{console.log('持续输出');if(fs.existsSync('finish')){clearInterval(timer);console.log('后台最终输出');}},100)");
 await create('前台任务',"console.log('前台')");
 await page.goto(url);await page.getByRole('button',{name:'后台任务',exact:true}).click();await page.getByRole('button',{name:'运行任务',exact:true}).click();
 await page.waitForFunction(()=>document.querySelector('.stdout')?.textContent.includes('开始'));await observe(page);
 await page.getByRole('button',{name:'前台任务',exact:true}).click();await page.waitForTimeout(500);requests.length=0;await page.evaluate(()=>window.mutations=0);
 await page.waitForTimeout(3000);await writeFile(path.join(project,'finish'),'done');
 await page.waitForFunction(()=>document.querySelector('.task-button[data-task-id="task-1"]')?.dataset.taskState==='Succeeded');
 assert.equal(await page.evaluate(()=>window.mutations),0,'detached task is not updated');
 assert.equal(requests.filter(value=>value.includes('/task-1/')&&value.endsWith('/logs')).length,0);
 await page.getByRole('button',{name:'后台任务',exact:true}).click();
 await page.waitForFunction(()=>document.querySelector('.stdout')?.textContent.includes('后台最终输出'));
 assert.equal(await page.locator('.task-status').getAttribute('data-state'),'Succeeded');
 await page.waitForTimeout(300);requests.length=0;
 await page.getByRole('button',{name:'前台任务',exact:true}).click();await page.getByRole('button',{name:'后台任务',exact:true}).click();await page.waitForTimeout(400);
 assert.equal(requests.filter(value=>value.endsWith('/logs')).length,0,'reselection uses the final cached snapshot');
 assert.equal((await api('/api/tasks'))[0].status,'Succeeded');
});

test('hidden windows stop polling and synchronize missed events on return',{timeout:60000},async t=>{
 const {page,api,create,url,requests}=await fixture(t);
 // Simulate a disconnected event channel: polling must still recover output.
 await page.route('**/api/events',route=>route.abort());
 await create('可恢复刷新',"let n=0;const timer=setInterval(()=>{console.log('输出 '+n);if(++n===12){clearInterval(timer);console.log('离开期间已完成');}},250)");
 await page.goto(url);await page.getByRole('button',{name:'运行任务',exact:true}).click();
 await page.waitForFunction(()=>document.querySelector('.stdout')?.textContent.includes('输出'));
 await page.evaluate(()=>{window.hiddenForTest=true;Object.defineProperty(document,'hidden',{configurable:true,get:()=>window.hiddenForTest});document.dispatchEvent(new Event('visibilitychange'));});
 await page.waitForTimeout(300);requests.length=0;await observe(page);await page.waitForTimeout(4500);
 assert.equal(requests.length,0,'no task or disk-log polling while the app is hidden');
 assert.equal(await page.evaluate(()=>window.mutations),0);
 assert.equal((await api('/api/tasks'))[0].status,'Succeeded');
 await page.evaluate(()=>{window.hiddenForTest=false;document.dispatchEvent(new Event('visibilitychange'));});
 await page.waitForFunction(()=>document.querySelector('.task-status')?.dataset.state==='Succeeded'&&document.querySelector('.stdout')?.textContent.includes('离开期间已完成'));
 assert.ok(requests.includes('/api/tasks'));
});

test('memory-only sessions retain streamed output without polling disk logs',{timeout:30000},async t=>{
 const {page,project,url,requests}=await fixture(t,{memory:true});
 await page.goto(url);await page.getByRole('button',{name:'运行任务',exact:true}).click();
 await page.waitForFunction(()=>document.querySelector('.stdout')?.textContent.includes('内存输出开始'));
 assert.equal(await page.locator('.execution-events>li').count(),0,'collapsed execution details do not build log rows');
 await openExecutionView(page,'执行过程');await page.getByRole('list',{name:'任务动态',exact:true}).getByText('内存输出开始',{exact:true}).first().waitFor();
 await openExecutionView(page,'原始日志与审查');assert.equal(await page.locator('.stdout').isVisible(),true);
 await page.evaluate(()=>{window.hiddenForTest=true;Object.defineProperty(document,'hidden',{configurable:true,get:()=>window.hiddenForTest});document.dispatchEvent(new Event('visibilitychange'));});
 await writeFile(path.join(project,'finish'),'done');await page.waitForTimeout(500);
 await page.evaluate(()=>{window.hiddenForTest=false;document.dispatchEvent(new Event('visibilitychange'));});
 await page.waitForFunction(()=>document.querySelector('.task-status')?.dataset.state==='Succeeded'&&document.querySelector('.stdout')?.textContent.includes('内存输出结束')&&document.querySelector('.stderr')?.textContent.includes('内存错误流'));
 assert.equal(requests.filter(value=>value.endsWith('/logs')).length,0);
});
