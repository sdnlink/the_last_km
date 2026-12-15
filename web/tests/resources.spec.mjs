import {openExecutionLogs} from './form-options.mjs';
import {selectContentCheck} from "./form-options.mjs";
import {openWorkspaceSection} from "./form-options.mjs";
import {openAdvancedTaskOptions} from "./form-options.mjs";
// Real Chrome/HTTP/Git; metadata scans and role processes are local, with no model calls.
import test from 'node:test';
import assert from 'node:assert/strict';
import {spawn,execFileSync} from 'node:child_process';
import {createInterface} from 'node:readline';
import {mkdtemp,mkdir,writeFile,readFile,rm,chmod} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import path from 'node:path';
const {chromium}=await import(process.env.PLAYWRIGHT_MODULE||'playwright');
for(const width of [1100,390])test(`shared resource quotas and preserved delivery at ${width}px`,{timeout:90000},async(t)=>{
 const root=await mkdtemp(path.join(tmpdir(),'native-resource-browser-')),project=path.join(root,'project'),state=path.join(root,'state');await mkdir(project);
 const git=(...args)=>execFileSync('git',['-C',project,...args],{encoding:'utf8'});
 git('init','-b','main');git('config','user.name','资源验收');git('config','user.email','test@localhost');await writeFile(path.join(project,'README.md'),'initial');git('add','.');git('commit','-m','初始化资源验收项目');
 await writeFile(path.join(project,'.git/quota-test.bin'),Buffer.alloc(2*1024*1024));
 const adapter=path.join(root,'role.cjs'),missing=path.join(root,'missing-cost');
 await writeFile(adapter,`#!${process.execPath}
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict'),args=process.argv.slice(2);
const text=fs.readFileSync(0,'utf8'),context=JSON.parse(text.slice(text.indexOf('本轮输入：')+'本轮输入：'.length).split(String.fromCharCode(10))[0]),result=context.report_template;
const contract=(id,verify)=>({id,module_id:'main',file:'app.txt',symbol:'deliver',objective:'交付实际内容',inputs:'原始需求',outputs:'app.txt',boundaries:['仅 app.txt'],verification:['Given 需求 | When 读取 | Then app.txt 是 delivered'],depends_on:verify?['BUILD']:[],delivery_scope:verify?'requirement':'function',criterion_ids:verify?['main:1','req:1:1']:['main:1'],check_ids:['check:1'],test_files:[],edit_files:verify?[]:['app.txt'],dispatch_requirements:verify?null:{workspace:'project_worktree',tests:[]},publication_check_ids:[],review_test:null,...(verify?{kind:'verification',publication_source_task:null}:{})});
if(context.stage==='plan')result.plan=[contract('BUILD',false),contract('VERIFY',true)];
if(context.stage==='coverage')result.action='accept';
if(context.stage==='execute'){
 if(context.task.id==='BUILD')fs.writeFileSync(path.join(context.workspace,'app.txt'),'delivered');
 assert.equal(fs.readFileSync(path.join(context.workspace,'app.txt'),'utf8'),'delivered');
 const log=path.join(context.execution_root,'actual.log');fs.writeFileSync(log,'content assertion passed');
 result.execution_results=[{check_id:'check:1',command:context.checks['check:1'],status:'passed',exit_code:0,stdout:log,stderr:'',artifacts:[log,path.join(context.workspace,'app.txt')]}];result.evidence=[log];
}
if(context.stage==='review'){assert.equal(fs.readFileSync(path.join(context.workspace,'app.txt'),'utf8'),'delivered');result.evidence=context.receipts[context.task.id].evidence;}
fs.writeFileSync(args[args.indexOf('-o')+1],JSON.stringify(result));
const usage={type:'turn.completed',usage:{input_tokens:10,cached_input_tokens:8,output_tokens:2}};
if(!fs.existsSync(${JSON.stringify(missing)}))usage.total_cost_usd=0.02;
console.log(JSON.stringify({type:'assistant',usage:{input_tokens:99999,output_tokens:99999},total_cost_usd:999}));
console.log(JSON.stringify(usage));console.log(JSON.stringify(usage));
`);await chmod(adapter,0o755);
 const server=spawn(process.env.AUTO_MONITOR_WEB_BIN||path.resolve('target/debug/auto-monitor-web'),['--bind','127.0.0.1:0','--data-dir',state],{stdio:['ignore','pipe','pipe']});let errors='';server.stderr.on('data',v=>errors+=v);
 t.after(async()=>{if(server.exitCode===null){const ended=new Promise(resolve=>server.once('exit',resolve));server.kill();await ended;}await rm(root,{recursive:true,force:true});});
 const url=await new Promise((resolve,reject)=>{const timer=setTimeout(()=>reject(new Error(errors)),15000);createInterface({input:server.stdout}).on('line',line=>{if(line.startsWith('Listening on ')){clearTimeout(timer);resolve(line.slice(13));}});server.on('error',reject);});
 const browser=await chromium.launch({executablePath:process.env.CHROME_BIN||'/usr/bin/google-chrome',headless:true,args:['--no-sandbox']});t.after(()=>browser.close());const page=await browser.newPage({viewport:{width,height:900}});const pageErrors=[];page.on('pageerror',e=>pageErrors.push(String(e)));
 const workflow=()=>readFile(path.join(state,'native-runs/task-1/workflow.json'),'utf8').then(JSON.parse);
 await page.goto(url);await page.getByRole('button',{name:'新建任务',exact:true}).click();const create=page.locator('#create-dialog');await create.locator('[name="task-kind"]').selectOption('agent');await openAdvancedTaskOptions(page);
 await page.getByLabel('交付类型',{exact:true}).selectOption('documentation');
 await create.getByLabel('任务名称',{exact:true}).fill('共享资源配额');await create.getByLabel('需求',{exact:true}).fill('交付 app.txt 并保留共享存储');await create.getByLabel('项目绝对路径',{exact:true}).fill(project);
 for(const role of ['worker','reviewer'])await create.locator(`[name="${role}-program"]`).fill(adapter);
 await create.getByText('进程与共享存储上限',{exact:true}).click();await create.getByLabel('单文件上限（MB，0 为不限）',{exact:true}).fill('64');await create.getByLabel('Git 历史上限（MB，0 为不限）',{exact:true}).fill('1');await create.getByLabel('共享编译缓存上限（MB，0 为不限）',{exact:true}).fill('8');
 await selectContentCheck(page,project);await page.getByText('每个派单验收交付后立即提交并合入 main',{exact:true}).waitFor();await create.getByRole('button',{name:'创建',exact:true}).click();await create.waitFor({state:'hidden'});
 await page.getByRole('tab',{name:'执行',exact:true}).click();await page.getByRole('button',{name:'运行任务',exact:true}).click();await openExecutionLogs(page);await page.locator('.execution-summary').filter({hasText:/Git 历史已达到 1 MB/}).waitFor();assert.equal((await workflow()).calls,0);
 await openWorkspaceSection(page,'资源配额');const resources=page.locator('details').filter({has:page.locator('summary').getByText('资源配额',{exact:true})});await resources.getByRole('button',{name:'刷新资源统计',exact:true}).click();await resources.locator('time').waitFor();
 const history=resources.locator('section').filter({has:page.getByRole('heading',{name:'Git 历史',exact:true})});await history.getByText(/MB.*1 MB/).waitFor();assert.equal((await workflow()).calls,0);
 await history.getByText('共享目录',{exact:true}).click();await history.getByText(path.join(project,'.git'),{exact:true}).waitFor();
 await page.reload();await openWorkspaceSection(page,'运行与资源');const budget=page.locator('form').filter({has:page.getByRole('button',{name:'更新运行上限',exact:true})});assert.equal(await budget.getByLabel('Git 历史上限（MB，0 为不限）',{exact:true}).inputValue(),'1');assert.equal(await budget.getByLabel('单文件上限（MB，0 为不限）',{exact:true}).inputValue(),'64');
 await budget.getByLabel('Git 历史上限（MB，0 为不限）',{exact:true}).fill('8');await budget.getByRole('button',{name:'更新运行上限',exact:true}).click();await page.locator('.task-button[aria-pressed="true"][data-task-state="Succeeded"]').waitFor();
 const result=await workflow();assert.equal(result.calls,6);assert.equal(result.config.file_size_mb,64);assert.equal(result.config.max_history_mb,8);assert.equal(await readFile(path.join(project,'app.txt'),'utf8'),'delivered');assert.equal((await readFile(path.join(project,'.git/quota-test.bin'))).length,2*1024*1024);
 await openWorkspaceSection(page,'运行与资源');await openWorkspaceSection(page,'资源配额');await resources.getByRole('button',{name:'刷新资源统计',exact:true}).click();await history.getByText(/MB.*8 MB/).waitFor();
 if(process.env.AUTO_MONITOR_UI_SCREENSHOTS){await mkdir(process.env.AUTO_MONITOR_UI_SCREENSHOTS,{recursive:true});await resources.scrollIntoViewIfNeeded();await page.screenshot({path:path.join(process.env.AUTO_MONITOR_UI_SCREENSHOTS,`resource-delivery-${width}.png`)});}
 assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),true);assert.deepEqual(pageErrors,[]);
 // A direct CLI limit cannot be silently claimed for an external daemon.
 await page.getByRole('button',{name:'新建任务',exact:true}).click();await create.locator('[name="task-kind"]').selectOption('agent');await openAdvancedTaskOptions(page);await create.getByLabel('任务名称',{exact:true}).fill('限制边界');await create.getByLabel('需求',{exact:true}).fill('验证配置');await create.getByLabel('项目绝对路径',{exact:true}).fill(project);await create.locator('[name="worker-provider"]').selectOption('paseo');
 for(const role of ['worker','reviewer'])await create.locator(`[name="${role}-program"]`).fill(adapter);await create.getByText('进程与共享存储上限',{exact:true}).click();await create.getByLabel('单进程内存上限（MB，0 为不限）',{exact:true}).fill('256');await create.getByRole('button',{name:'创建',exact:true}).click();await create.locator('[role="alert"]').filter({hasText:/独立 daemon/}).waitFor();
 const list=await fetch(url+'/api/tasks').then(r=>r.json());assert.equal(list.length,1);
});
