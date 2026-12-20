import {openAdvancedTaskOptions} from "./form-options.mjs";
// Real scanner/preflight API, Chrome, isolated roles, project tests and Git delivery.
import test from "node:test";
import assert from "node:assert/strict";
import {spawn,execFileSync} from "node:child_process";
import {createInterface} from "node:readline";
import {mkdtemp,mkdir,writeFile,readFile,rm,chmod,access} from "node:fs/promises";
import {tmpdir} from "node:os";
import path from "node:path";
const {chromium}=await import(process.env.PLAYWRIGHT_MODULE||"playwright");
for(const width of [1100,390])test(`scan, select, preflight and deliver existing checks at ${width}px`,{timeout:60000},async(t)=>{
  const root=await mkdtemp(path.join(tmpdir(),"native-checks-browser-")),project=path.join(root,"project with spaces");
  await mkdir(path.join(project,"tests"),{recursive:true});
  const git=(...args)=>execFileSync("git",["-C",project,...args],{encoding:"utf8"});
  git("init","-b","main");git("config","user.name","扫描测试");git("config","user.email","test@localhost");
  const source="const test=require('node:test'),assert=require('node:assert/strict'),fs=require('node:fs');test('real delivery',()=>assert.equal(fs.readFileSync('app.txt','utf8'),'delivered'));\n";
  const testFile=path.join(project,"tests/delivery test.test.cjs");await writeFile(testFile,source);
  await writeFile(path.join(project,"package.json"),JSON.stringify({scripts:{test:"node --test",pretest:"node -e \"require('fs').writeFileSync('hook-ran','bad')\""},devDependencies:{"unused-for-native-check":"1"}}));
  git("add",".");git("commit","-m","初始化扫描验收项目");
  const adapter=path.join(root,"role.cjs");
  await writeFile(adapter,`#!${process.execPath}
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict'),{spawnSync}=require('node:child_process');
const args=process.argv.slice(2),text=fs.readFileSync(0,'utf8'),context=JSON.parse(text.slice(text.indexOf('本轮输入：')+'本轮输入：'.length).split('\\n')[0]),report=context.report_template;
assert.equal(context.acceptance_preflight.acceptance,false);assert.equal(context.acceptance_plan.selected_ids[0],'node-test');
const contract=(id,verify)=>({id,module_id:'main',file:'app.txt',symbol:'deliver',objective:'交付现有测试验证的行为',inputs:'需求和已有测试',outputs:'app.txt',boundaries:['仅 app.txt'],verification:['Given 需求 | When 运行已有测试 | Then app.txt 内容为 delivered'],depends_on:verify?['BUILD']:[],delivery_scope:verify?'requirement':'function',criterion_ids:verify?['main:1','req:1:1']:['main:1'],check_ids:Object.keys(context.checks),test_files:[],edit_files:verify?[]:['app.txt'],dispatch_requirements:verify?null:{workspace:'project_worktree',tests:[]},publication_check_ids:[],review_test:null,...(verify?{kind:'verification',publication_source_task:null}:{})});
if(context.stage==='plan')report.plan=[contract('BUILD',false),contract('VERIFY',true)];
if(context.stage==='coverage')report.action='accept';
if(context.stage==='execute'){
 if(context.task.id==='BUILD')fs.writeFileSync(path.join(context.workspace,'app.txt'),'delivered');
 report.execution_results=Object.entries(context.checks).map(([id,command])=>{
  const result=spawnSync('/bin/sh',['-c',command],{cwd:context.workspace,encoding:'utf8'});assert.equal(result.status,0,result.stderr);
  const stdout=path.join(context.execution_root,id+'.stdout'),stderr=path.join(context.execution_root,id+'.stderr');fs.writeFileSync(stdout,result.stdout);fs.writeFileSync(stderr,result.stderr);
  return {check_id:id,command,status:'passed',exit_code:0,stdout,stderr,artifacts:[stdout,stderr]};
 });report.evidence=report.execution_results.map((row)=>row.stdout);
}
if(context.stage==='review'){
 const worker=context.receipts[context.task.id];assert.ok(worker.execution_results.every((row)=>row.exit_code===0));
 const actual=worker.execution_results.find((row)=>row.command.includes('--test'));assert.match(fs.readFileSync(actual.stdout,'utf8'),/# pass 1/);
 assert.throws(()=>fs.writeFileSync(path.join(context.workspace,'reviewer-write'),'bad'));report.evidence=worker.evidence;
}
fs.writeFileSync(args[args.indexOf('-o')+1],JSON.stringify(report));
`);await chmod(adapter,0o755);
  const serverEnvironment={...process.env};delete serverEnvironment.NODE_TEST_CONTEXT;
  const state=path.join(root,"state"),server=spawn(process.env.AUTO_MONITOR_WEB_BIN||path.resolve("target/debug/auto-monitor-web"),["--bind","127.0.0.1:0","--data-dir",state],{stdio:["ignore","pipe","pipe"],env:serverEnvironment});
  let stderr="";server.stderr.on("data",chunk=>{stderr+=chunk;});
  t.after(async()=>{if(server.exitCode===null){const ended=new Promise(resolve=>server.once("exit",resolve));server.kill();await ended;}await rm(root,{recursive:true,force:true});});
  const url=await new Promise((resolve,reject)=>{const timer=setTimeout(()=>reject(new Error(stderr)),15000);createInterface({input:server.stdout}).on("line",line=>{if(line.startsWith("Listening on ")){clearTimeout(timer);resolve(line.slice(13));}});server.on("error",reject);});
  const browser=await chromium.launch({executablePath:process.env.CHROME_BIN||"/usr/bin/google-chrome",headless:true,args:["--no-sandbox"]});t.after(()=>browser.close());
  const page=await browser.newPage({viewport:{width,height:844}});const errors=[];page.on("pageerror",error=>errors.push(String(error)));
  await page.goto(url);await page.getByRole("button",{name:"新建任务",exact:true}).click();await page.locator('[name="task-kind"]').selectOption("agent");await openAdvancedTaskOptions(page);
  await page.getByText('模块与逐条需求验收',{exact:true}).click();
  await page.getByRole('button',{name:'添加业务模块',exact:true}).click();
  assert.equal(await page.getByLabel('先确认方案，再逐模块验收').isVisible(),false);
  assert.equal(await page.getByLabel('验收后由我签收').isVisible(),false);
  await page.getByRole('button',{name:'移除业务模块',exact:true}).click();
  await page.getByText('模块与逐条需求验收',{exact:true}).click();
 await page.getByLabel('交付类型',{exact:true}).selectOption('documentation');
  await page.getByLabel("任务名称",{exact:true}).fill("扫描后的真实交付");await page.getByLabel("需求",{exact:true}).fill("实现 app.txt 内容 delivered，运行已有行为测试后交付");
  for(const role of ["worker","reviewer","referee"])await page.locator(`[name="${role}-program"]`).fill(adapter);
  await page.getByText('每个派单验收交付后立即提交并合入 main',{exact:true}).waitFor();
  const scanner=page.locator("#project-checks"),scan=scanner.getByRole("button",{name:"扫描已有检查",exact:true}),preflight=scanner.getByRole("button",{name:"预检所选检查",exact:true});
  await scan.click();await scanner.getByText("请先填写项目绝对路径",{exact:true}).waitFor();
  await page.getByLabel("项目绝对路径",{exact:true}).fill(project);await scan.click();
  await scanner.getByRole("checkbox",{name:"Node 内置自动化测试",exact:true}).waitFor();assert.equal(await preflight.isDisabled(),true);
  assert.equal(await page.locator('#create-dialog [name="checks"]').count(),0);
  assert.equal(await scanner.getByText("扫描配置",{exact:true}).count(),0);
  await scanner.getByRole("checkbox",{name:"JavaScript 自动化测试",exact:true}).check();await preflight.click();
  await scanner.getByText("缺少运行前提，可由 Worker 准备环境",{exact:true}).waitFor();assert.match(await scanner.locator('.check-preflight').textContent(),/node_modules/);
  await scanner.getByRole("checkbox",{name:"JavaScript 自动化测试",exact:true}).uncheck();assert.equal(await preflight.isDisabled(),true);
  await scanner.getByRole("checkbox",{name:"Node 内置自动化测试",exact:true}).check();await preflight.click();
  await scanner.getByText("运行前提已具备，尚未执行检查",{exact:true}).waitFor();
  await assert.rejects(access(path.join(project,"app.txt")));await assert.rejects(access(path.join(project,"hook-ran")));await assert.rejects(access(path.join(project,"node_modules")));
  await page.getByText("模块与逐条需求验收",{exact:true}).click();
  assert.match(await page.getByLabel("已登记检查",{exact:true}).textContent(),/delivery test\.test\.cjs/);
  // A draft must not silently use changed discovery results or mutate Git.
  await writeFile(testFile,source+"// changed entry\n");git("add",".");git("commit","-m","调整测试数据以核对重新扫描");
  await page.getByRole("button",{name:"创建",exact:true}).click();await page.locator("#create-error").getByText(/重新扫描/).waitFor();
  assert.equal(git("worktree","list","--porcelain").match(/worktree /g).length,1);
  await scan.click();await scanner.getByRole("checkbox",{name:"Node 内置自动化测试",exact:true}).check();await preflight.click();
  await scanner.getByText("运行前提已具备，尚未执行检查",{exact:true}).waitFor();
  if(process.env.AUTO_MONITOR_UI_SCREENSHOTS){await mkdir(process.env.AUTO_MONITOR_UI_SCREENSHOTS,{recursive:true});await page.screenshot({path:path.join(process.env.AUTO_MONITOR_UI_SCREENSHOTS,`scan-${width}.png`)});}
  await page.getByRole("button",{name:"创建",exact:true}).click();await page.getByRole("button",{name:"运行任务",exact:true}).waitFor();
  const taskId=(await fetch(url+"/api/tasks").then(response=>response.json())).find(task=>task.name==="扫描后的真实交付").id;
  const run=path.join(state,"native-runs",taskId);
  await page.getByRole("button",{name:"运行任务",exact:true}).click();await page.locator('.task-status[data-state="Succeeded"]').waitFor({timeout:30000}).catch(async(error)=>{
    const workflow=JSON.parse(await readFile(path.join(run,"workflow.json"),"utf8"));
    t.diagnostic(JSON.stringify({calls:workflow.calls,error:workflow.last_error,phase:workflow.pending_phase,selection:workflow.config.acceptance_plan}));
    for(let call=1;call<=Math.min(workflow.calls,15);call++){try{const c=JSON.parse(await readFile(path.join(run,"turns",String(call).padStart(6,"0"),"context.json"),"utf8"));t.diagnostic(JSON.stringify({call,stage:c.stage,error:c.report_error}));}catch{}}
    for(const call of [1,4,workflow.calls]){try{t.diagnostic(await readFile(path.join(run,"turns",String(call).padStart(6,"0"),"stderr.log"),"utf8"));}catch{}}
    throw error;
  });
  assert.equal(await readFile(path.join(project,"app.txt"),"utf8"),"delivered");await assert.rejects(access(path.join(project,"hook-ran")));
  await page.reload();await page.locator('.task-status[data-state="Succeeded"]').waitFor();
  const saved=JSON.parse(await readFile(path.join(run,"workflow.json"),"utf8"));
  assert.deepEqual(saved.config.acceptance_plan.selected_ids,["node-test"]);assert.equal(saved.calls,6);
  assert.equal(saved.deliveries.filter(row=>row.kind==="accepted").length,2);
  assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),true);assert.deepEqual(errors,[]);
});
