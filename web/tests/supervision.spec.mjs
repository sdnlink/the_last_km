import {openAppSettingsPage} from "./form-options.mjs";
import {openWorkspacePanel} from "./form-options.mjs";
import test from "node:test";
import assert from "node:assert/strict";
import {spawn,execFileSync} from "node:child_process";
import {createInterface} from "node:readline";
import {mkdtemp,mkdir,writeFile,readFile,rm,chmod} from "node:fs/promises";
import {tmpdir} from "node:os";
import path from "node:path";
const {chromium}=await import(process.env.PLAYWRIGHT_MODULE||"playwright");
for(const width of [1100,390])test(`global and task supervision persists and recovers at ${width}px`,{timeout:90000},async(t)=>{
 const root=await mkdtemp(path.join(tmpdir(),"native-supervision-browser-")),state=path.join(root,"state");await mkdir(state);
 const paseo=path.join(root,"paseo.cjs");
 await writeFile(paseo,`#!${process.execPath}
const fs=require('node:fs'),path=require('node:path');const args=process.argv.slice(2);
if(args[0]!=='schedule'){console.log(args.includes('--version')?'controlled Paseo 1.0':'[]');process.exit(0);}
if(fs.existsSync('service-off'))process.exit(3);
const file='schedules.json',rows=fs.existsSync(file)?JSON.parse(fs.readFileSync(file)):[],action=args[1];
const flag=(name)=>args[args.indexOf(name)+1];let result;
if(action==='ls')result=rows;
if(action==='create'){
 if(fs.existsSync('fail-create'))process.exit(4);
 result={id:'schedule-'+(rows.length+1),name:flag('--name'),cadence:'cron:'+flag('--cron')+' ('+flag('--timezone')+')',target:'new-agent:'+flag('--provider'),status:'active',nextRunAt:'2035-01-01T00:00:00Z',prompt:args[args.length-2],cwd:flag('--cwd')};rows.push(result);
}
if(['update','pause','resume'].includes(action)){
 result=rows.find(row=>row.id===args[2]);if(!result)process.exit(5);
 if(action==='update'){result.name=flag('--name');result.cadence='cron:'+flag('--cron')+' ('+flag('--timezone')+')';result.target='new-agent:'+flag('--provider');result.prompt=flag('--prompt');}
 else{result.status=action==='pause'?'paused':'active';result.nextRunAt=action==='pause'?null:'2035-01-01T00:00:00Z';}
}
if(!result)process.exit(6);if(action!=='ls')fs.writeFileSync(file,JSON.stringify(rows));
const calls=fs.existsSync('schedule-calls.json')?JSON.parse(fs.readFileSync('schedule-calls.json')):[];calls.push(args);fs.writeFileSync('schedule-calls.json',JSON.stringify(calls));
console.log(JSON.stringify(result));
`);await chmod(paseo,0o755);await writeFile(path.join(state,"agent-settings.json"),JSON.stringify({agents:{paseo:{executable:paseo}}}));
 const binary=process.env.AUTO_MONITOR_WEB_BIN||path.resolve("target/debug/auto-monitor-web"),server=spawn(binary,["--bind","127.0.0.1:0","--data-dir",state],{stdio:["ignore","pipe","pipe"]});let errors="";server.stderr.on("data",chunk=>{errors+=chunk;});
 t.after(async()=>{if(server.exitCode===null){const ended=new Promise(resolve=>server.once("exit",resolve));server.kill();await ended;}await rm(root,{recursive:true,force:true});});
 const url=await new Promise((resolve,reject)=>{const timer=setTimeout(()=>reject(new Error(errors)),15000);createInterface({input:server.stdout}).on("line",line=>{if(line.startsWith("Listening on ")){clearTimeout(timer);resolve(line.slice(13));}});server.on("error",reject);});
 const browser=await chromium.launch({executablePath:process.env.CHROME_BIN||"/usr/bin/google-chrome",headless:true,args:["--no-sandbox"]});t.after(()=>browser.close());const page=await browser.newPage({viewport:{width,height:900}});const pageErrors=[];page.on('pageerror',error=>pageErrors.push(String(error)));
 page.on('response',async response=>{if(response.url().endsWith('/supervision')&&!response.ok())t.diagnostic(`supervision HTTP ${response.status()}: ${await response.text()}`);});
 await page.goto(url);await openAppSettingsPage(page,'全局巡检');
 let global=page.locator('[data-supervision-scope="global"]');await global.getByText('尚未启用',{exact:true}).waitFor();
 await global.getByLabel('巡检频率（Cron）',{exact:true}).fill('0 0 1 1 *');await global.getByLabel('时区',{exact:true}).fill('UTC');await global.getByLabel('执行器 / 模型',{exact:true}).fill('codex/gpt-6.1-sol');
 await global.getByRole('button',{name:'保存日程',exact:true}).click();await global.getByText('巡检已启用',{exact:true}).waitFor();
 const rows=()=>readFile(path.join(state,'schedules.json'),'utf8').then(JSON.parse);const first=(await rows())[0];assert.match(first.prompt,/watch --data-dir/);assert.match(first.prompt,/--iterations 1/);assert.equal(first.prompt.split('\n')[1].includes('--task '),false);
 await global.getByRole('button',{name:'暂停巡检',exact:true}).click();await global.getByText('巡检已暂停',{exact:true}).waitFor();
 await global.getByLabel('巡检频率（Cron）',{exact:true}).fill('0 3 1 1 *');await global.getByRole('button',{name:'保存日程',exact:true}).click();await global.getByText('巡检已暂停',{exact:true}).waitFor();assert.equal((await rows())[0].id,first.id);
 await page.reload();await openAppSettingsPage(page,'全局巡检');global=page.locator('[data-supervision-scope="global"]');await global.getByText('巡检已暂停',{exact:true}).waitFor();assert.equal(await global.getByLabel('巡检频率（Cron）',{exact:true}).inputValue(),'0 3 1 1 *');
 await global.getByRole('button',{name:'恢复巡检',exact:true}).click();await global.getByText('巡检已启用',{exact:true}).waitFor();
 if(process.env.AUTO_MONITOR_UI_SCREENSHOTS){await mkdir(process.env.AUTO_MONITOR_UI_SCREENSHOTS,{recursive:true});await page.screenshot({path:path.join(process.env.AUTO_MONITOR_UI_SCREENSHOTS,`supervision-global-${width}.png`)});}
 // Saving the task must succeed even when the optional remote schedule fails.
 await writeFile(path.join(state,'fail-create'),'');await page.getByRole('button',{name:'关闭设置',exact:true}).click();await page.getByRole('button',{name:'新建任务',exact:true}).click();const create=page.locator('#create-dialog');await create.locator('[name="task-kind"]').selectOption('command');
 await create.getByLabel('任务名称',{exact:true}).fill('巡检配置保留');await create.getByLabel('模块名称',{exact:true}).fill('命令任务');await create.getByLabel('可执行文件绝对路径',{exact:true}).fill('/usr/bin/true');await create.getByLabel('工作目录绝对路径',{exact:true}).fill(root);
 await create.getByText('定时巡检（可选）',{exact:true}).click();await create.getByLabel('启用任务巡检',{exact:true}).check();
 await create.getByLabel('巡检频率（Cron）',{exact:true}).fill('0 7 1 1 *');await create.getByLabel('时区',{exact:true}).fill('Asia/Shanghai');await create.getByLabel('执行器 / 模型',{exact:true}).fill('codex/gpt-6.1-sol');
 await create.getByRole('button',{name:'创建',exact:true}).click();await page.locator('[data-supervision-scope="task-1"] [role="alert"]').getByText(/任务已创建/).waitFor();await page.getByRole('heading',{name:'巡检配置保留',exact:true}).waitFor();assert.equal((await rows()).length,1);
 const task=page.locator('[data-supervision-scope="task-1"]');await openWorkspacePanel(page,task);await task.getByText('尚未启用',{exact:true}).waitFor();assert.equal(await task.getByLabel('巡检频率（Cron）',{exact:true}).inputValue(),'0 7 1 1 *');
 await rm(path.join(state,'fail-create'));await task.getByRole('button',{name:'保存日程',exact:true}).click();await task.getByText('巡检已启用',{exact:true}).waitFor();assert.equal((await rows()).length,2);assert.match((await rows())[1].prompt,/--task task-1/);assert.equal((await rows())[1].prompt.includes('巡检配置保留'),false);
 await task.getByRole('button',{name:'暂停巡检',exact:true}).click();await task.getByText('巡检已暂停',{exact:true}).waitFor();
 const before=await readFile(path.join(state,'native-tasks/task-1.json'),'utf8');const snapshot=JSON.parse(execFileSync(binary,['watch','--data-dir',state,'--task','task-1','--iterations','1'],{encoding:'utf8'}));assert.equal(snapshot[0].id,'task-1');assert.equal(await readFile(path.join(state,'native-tasks/task-1.json'),'utf8'),before);
 await writeFile(path.join(state,'service-off'),'');await task.getByRole('button',{name:'刷新日程',exact:true}).click();await task.getByText('巡检服务不可用',{exact:true}).waitFor();assert.equal(await task.getByRole('button',{name:'保存日程',exact:true}).isEnabled(),true);
 await rm(path.join(state,'service-off'));await task.getByRole('button',{name:'刷新日程',exact:true}).click();await task.getByText('巡检已暂停',{exact:true}).waitFor();
 if(process.env.AUTO_MONITOR_UI_SCREENSHOTS)await page.screenshot({path:path.join(process.env.AUTO_MONITOR_UI_SCREENSHOTS,`supervision-task-${width}.png`)});
 const calls=JSON.parse(await readFile(path.join(state,'schedule-calls.json'),'utf8'));assert.equal(calls.some(args=>args.includes('run-once')||args.includes('--run-now')),false);assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),true);assert.deepEqual(pageErrors,[]);
});
