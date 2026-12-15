import {openExecutionLogs} from './form-options.mjs';
import {selectContentCheck} from "./form-options.mjs";
import {openWorkspaceSection} from "./form-options.mjs";
import {openAdvancedTaskOptions} from "./form-options.mjs";
// Real Chrome/HTTP/Git with a native CLI-shaped controlled role. No billed model calls.
import test from 'node:test';
import assert from 'node:assert/strict';
import {spawn,execFileSync} from 'node:child_process';
import {createInterface} from 'node:readline';
import {mkdtemp,mkdir,writeFile,readFile,rm,chmod} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import path from 'node:path';
const {chromium}=await import(process.env.PLAYWRIGHT_MODULE||'playwright');
for(const width of [1100,390])test(`reported usage and budget continuation at ${width}px`,{timeout:90000},async(t)=>{
 const root=await mkdtemp(path.join(tmpdir(),'native-meter-browser-')),project=path.join(root,'project'),state=path.join(root,'state');await mkdir(project);
 const git=(...args)=>execFileSync('git',['-C',project,...args],{encoding:'utf8'});
 git('init','-b','main');git('config','user.name','预算验收');git('config','user.email','test@localhost');await writeFile(path.join(project,'README.md'),'initial');git('add','.');git('commit','-m','初始化预算验收项目');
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
 const wait=async predicate=>{for(let i=0;i<600;i++){try{const v=await workflow();if(predicate(v))return v;}catch{}await new Promise(r=>setTimeout(r,50));}throw new Error('预算检查点未达到预期');};
 await page.goto(url);await page.getByRole('button',{name:'新建任务',exact:true}).click();const create=page.locator('#create-dialog');await create.locator('[name="task-kind"]').selectOption('agent');await openAdvancedTaskOptions(page);
 await page.getByLabel('交付类型',{exact:true}).selectOption('documentation');
 await create.getByLabel('任务名称',{exact:true}).fill('模型预算交付');await create.getByLabel('需求',{exact:true}).fill('交付 app.txt 并独立实测');await create.getByLabel('项目绝对路径',{exact:true}).fill(project);
 for(const role of ['worker','reviewer'])await create.locator(`[name="${role}-program"]`).fill(adapter);
 await create.getByLabel('累计 Token 上限（0 为不限）',{exact:true}).fill('24');await create.getByLabel('累计费用上限（美元，0 为不限）',{exact:true}).fill('1');await selectContentCheck(page,project);await page.getByText('每个派单验收交付后立即提交并合入 main',{exact:true}).waitFor();await create.getByRole('button',{name:'创建',exact:true}).click();await create.waitFor({state:'hidden'});
 await page.getByRole('button',{name:'运行任务',exact:true}).click();await wait(v=>v.calls===2&&v.active_since===null&&v.provider_usage.tokens===24);await page.getByRole('button',{name:'暂停自动恢复',exact:true}).waitFor();
 await openWorkspaceSection(page,'运行与资源');
 const budget=page.locator('form').filter({has:page.getByRole('button',{name:'更新运行上限',exact:true})});
 assert.equal(await budget.getByLabel('累计 Token 上限（0 为不限）',{exact:true}).inputValue(),'24');
 await budget.getByLabel('累计 Token 上限（0 为不限）',{exact:true}).fill('1000');await budget.getByLabel('累计费用上限（美元，0 为不限）',{exact:true}).fill('0.06');await budget.getByRole('button',{name:'更新运行上限',exact:true}).click();
 await wait(v=>v.calls===3&&v.active_since===null&&v.provider_usage.tokens===36);await page.getByRole('button',{name:'暂停自动恢复',exact:true}).waitFor();
 let snapshot=await workflow();const candidate=snapshot.binding.candidate_id;assert.equal(snapshot.provider_usage.cost_usd,0.06);assert.equal(snapshot.provider_usage.unknown_cost_turns,0);
 await page.reload();await openWorkspaceSection(page,'运行与资源');assert.equal(await budget.getByLabel('累计费用上限（美元，0 为不限）',{exact:true}).inputValue(),'0.06');
 await openWorkspaceSection(page,'用量与预算');const usage=page.locator('[aria-label="模型用量"]');await usage.getByText('36',{exact:true}).waitFor();await usage.getByText('0.06',{exact:true}).waitFor();await openExecutionLogs(page);await page.locator('.execution-summary').filter({hasText:/累计费用已到上限/}).waitFor();
 if(process.env.AUTO_MONITOR_UI_SCREENSHOTS){await mkdir(process.env.AUTO_MONITOR_UI_SCREENSHOTS,{recursive:true});await page.screenshot({path:path.join(process.env.AUTO_MONITOR_UI_SCREENSHOTS,`metering-wait-${width}.png`),fullPage:true});}
 // Raising a cap below consumed usage is rejected without resetting either counter.
 await openWorkspaceSection(page,'运行与资源');
 await budget.getByLabel('累计费用上限（美元，0 为不限）',{exact:true}).fill('0.05');await budget.getByRole('button',{name:'更新运行上限',exact:true}).click();await page.getByText(/费用上限须不小于已报告费用/).waitFor();snapshot=await workflow();assert.equal(snapshot.config.max_cost_usd,0.06);assert.equal(snapshot.binding.candidate_id,candidate);
 await writeFile(missing,'');await budget.getByLabel('累计费用上限（美元，0 为不限）',{exact:true}).fill('0');await budget.getByRole('button',{name:'更新运行上限',exact:true}).click();await wait(v=>v.calls===6&&v.active_since===null&&v.provider_usage.tokens===72);
 await page.getByRole('tab',{name:'执行',exact:true}).click();await page.locator('.task-status[data-state="Succeeded"]').waitFor();snapshot=await workflow();assert.equal(snapshot.provider_usage.cost_usd,0.06);assert.equal(snapshot.provider_usage.unknown_cost_turns,3);assert.equal(snapshot.provider_usage.accounted_calls,6);assert.equal(await readFile(path.join(project,'app.txt'),'utf8'),'delivered');
 await openWorkspaceSection(page,'用量与预算');await usage.getByText('0.06（另有 3 次未报告）',{exact:true}).waitFor();assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),true);assert.deepEqual(pageErrors,[]);
 assert.equal(await budget.locator('[role="alert"]').isVisible(),false);await openWorkspaceSection(page,'用量与预算');await usage.scrollIntoViewIfNeeded();
 if(process.env.AUTO_MONITOR_UI_SCREENSHOTS)await page.screenshot({path:path.join(process.env.AUTO_MONITOR_UI_SCREENSHOTS,`metering-delivered-${width}.png`),fullPage:true});
});
