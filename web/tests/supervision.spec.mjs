import {openAppSettingsPage,openWorkspacePanel} from './form-options.mjs';
import test from 'node:test';
import assert from 'node:assert/strict';
import {spawn,execFileSync} from 'node:child_process';
import {createInterface} from 'node:readline';
import {mkdtemp,mkdir,readFile,writeFile,rename,rm} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import path from 'node:path';
const {chromium}=await import(process.env.PLAYWRIGHT_MODULE||'playwright');
for(const width of [1100,390])test(`native supervision runs without Paseo at ${width}px`,{timeout:90000},async t=>{
 const root=await mkdtemp(path.join(tmpdir(),'native-supervision-browser-')),state=path.join(root,'state');await mkdir(state);
 const binary=process.env.AUTO_MONITOR_WEB_BIN||path.resolve('target/debug/auto-monitor-web');
 const server=spawn(binary,['--bind','127.0.0.1:0','--data-dir',state],{stdio:['ignore','pipe','pipe']});let errors='';server.stderr.on('data',chunk=>errors+=chunk);
 t.after(async()=>{if(server.exitCode===null){const ended=new Promise(resolve=>server.once('exit',resolve));server.kill();await ended;}await rm(root,{recursive:true,force:true});});
 const url=await new Promise((resolve,reject)=>{const timer=setTimeout(()=>reject(Error(errors)),15000);createInterface({input:server.stdout}).on('line',line=>{if(line.startsWith('Listening on ')){clearTimeout(timer);resolve(line.slice(13));}});server.on('error',reject);});
 const browser=await chromium.launch({executablePath:process.env.CHROME_BIN||'/usr/bin/google-chrome',headless:true,args:['--no-sandbox']});t.after(()=>browser.close());
 const page=await browser.newPage({viewport:{width,height:900}});const pageErrors=[];page.on('pageerror',error=>pageErrors.push(String(error)));
 await page.goto(url);await openAppSettingsPage(page,'全局巡检');const global=page.locator('[data-supervision-scope="global"]');await global.getByText('尚未启用',{exact:true}).waitFor();
 await global.getByLabel('巡检频率（Cron）',{exact:true}).fill('* * * * *');await global.getByRole('button',{name:'保存日程',exact:true}).click();await global.getByText('巡检已启用',{exact:true}).waitFor();
 const store=path.join(state,'supervision.json');const read=()=>readFile(store,'utf8').then(JSON.parse);
 assert.equal((await read()).scopes.global.preferences.provider,'native');
 await global.getByRole('button',{name:'暂停巡检',exact:true}).click();await global.getByText('巡检已暂停',{exact:true}).waitFor();
 await page.reload();await openAppSettingsPage(page,'全局巡检');await global.getByText('巡检已暂停',{exact:true}).waitFor();
 await global.getByRole('button',{name:'恢复巡检',exact:true}).click();await global.getByText('巡检已启用',{exact:true}).waitFor();
 await page.getByRole('button',{name:'关闭设置',exact:true}).click();await page.getByRole('button',{name:'新建任务',exact:true}).click();const create=page.locator('#create-dialog');await create.locator('[name="task-kind"]').selectOption('command');
 await create.getByLabel('任务名称',{exact:true}).fill('巡检任务');await create.getByLabel('模块名称',{exact:true}).fill('命令任务');await create.getByLabel('可执行文件绝对路径',{exact:true}).fill(process.execPath);await create.getByLabel('工作目录绝对路径',{exact:true}).fill(root);
 await create.getByText('定时巡检（可选）',{exact:true}).click();await create.getByLabel('启用任务巡检',{exact:true}).check();await create.getByLabel('巡检频率（Cron）',{exact:true}).fill('* * * * *');
 await create.getByRole('button',{name:'创建',exact:true}).click();await page.getByRole('region',{name:'巡检任务',exact:true}).waitFor();
 const task=page.locator('[data-supervision-scope="task-1"]');await openWorkspacePanel(page,task);await task.getByText('巡检已启用',{exact:true}).waitFor();
 const before=await readFile(path.join(state,'native-tasks/task-1.json'),'utf8');
 if(width===1100){
  const value=await read();value.scopes.global.last_view.next_run_at='2000-01-01T00:00:00Z';value.scopes['task-1'].last_view.next_run_at='2000-01-01T00:00:00Z';
  await writeFile(store+'.tmp',JSON.stringify(value));await rename(store+'.tmp',store);
  const until=Date.now()+45000;let current;
  while(Date.now()<until){current=await read();if(current.scopes.global.last_report?.inspected_at&&current.scopes['task-1'].last_report?.inspected_at)break;await new Promise(resolve=>setTimeout(resolve,200));}
  assert.equal(current.scopes.global.last_report.tasks[0].id,'task-1');assert.equal(current.scopes['task-1'].last_report.tasks.length,1);
  assert.equal(await readFile(path.join(state,'native-tasks/task-1.json'),'utf8'),before);
  await task.getByRole('button',{name:'刷新日程',exact:true}).click();await task.getByText(/上次巡检/).waitFor();
 }
 const snapshot=JSON.parse(execFileSync(binary,['watch','--data-dir',state,'--task','task-1','--iterations','1'],{encoding:'utf8'}));assert.equal(snapshot[0].id,'task-1');assert.deepEqual(pageErrors,[]);
});
