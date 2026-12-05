// Controlled role executables, real HTTP server/Chrome/Git. No remote model calls.
import test from "node:test";
import assert from "node:assert/strict";
import { spawn, execFileSync } from "node:child_process";
import { createInterface } from "node:readline";
import { mkdtemp, mkdir, writeFile, readFile, rm, chmod } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
const {chromium} = await import(process.env.PLAYWRIGHT_MODULE || "playwright");
const binary = process.env.AUTO_MONITOR_WEB_BIN || path.resolve("target/debug/auto-monitor-web");
async function waitWorkflow(file,predicate){
  const until=Date.now()+10000;
  while(Date.now()<until){try{const value=JSON.parse(await readFile(file,"utf8"));if(predicate(value))return value;}catch(error){if(error.code!=="ENOENT")throw error;}await new Promise((resolve)=>setTimeout(resolve,30));}
  throw new Error("原生检查点未保存预期的页面操作");
}
for (const width of [1100,390]) test(`native AI requirement to reviewed Git delivery at ${width}px`,{timeout:60000},async(t)=>{
  const root=await mkdtemp(path.join(tmpdir(),"native-agent-browser-"));
  const project=path.join(root,"project");await mkdir(project);
  const git=(...args)=>execFileSync("git",["-C",project,...args],{encoding:"utf8"});
  git("init","-b","main");git("config","user.name","原生测试");git("config","user.email","test@localhost");
  await writeFile(path.join(project,"README.md"),"initial");git("add",".");git("commit","-m","初始化测试项目");
  const adapter=path.join(root,"role.cjs");
  await writeFile(adapter,`#!${process.execPath}
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict');
const args=process.argv.slice(2);const text=args[args.length-1]==='-'?fs.readFileSync(0,'utf8'):args[args.length-1];
const context=JSON.parse(text.slice(text.indexOf('本轮输入：')+'本轮输入：'.length));
const result=context.report_template;const root=context.workspace;
assert.equal(context.agent.model,'saved-default-model');
const contract=(id,verification)=>({id,module_id:'main',file:'app.txt',symbol:'deliver',objective:'交付行为',inputs:'需求',outputs:'交付文件',boundaries:['仅 app.txt'],verification:['Given 需求 | When 运行 | Then app.txt 是 delivered'],depends_on:verification?['BUILD']:[],delivery_scope:verification?'requirement':'function',criterion_ids:verification?['main:1','req:1:1']:['main:1'],check_ids:['content'],test_files:[],edit_files:verification?[]:['app.txt'],dispatch_requirements:verification?null:{workspace:'project_worktree',tests:[]},publication_check_ids:[],review_test:null,...(verification?{kind:'verification',publication_source_task:null}:{})});
if(context.stage==='plan')result.plan=[contract('BUILD',false),contract('VERIFY',true)];
if(context.stage==='coverage')result.action='accept';
if(context.stage==='execute'){
 if(args.includes('resume'))assert.ok(args.indexOf('--add-dir')<args.indexOf('resume'),'Codex exec root options must precede resume');
 console.log(JSON.stringify({type:'thread.started',thread_id:'00000000-0000-4000-8000-000000000001'}));
 if(context.task.id==='BUILD')fs.writeFileSync(path.join(root,'app.txt'),'delivered');
 assert.equal(fs.readFileSync(path.join(root,'app.txt'),'utf8'),'delivered');
 const log=path.join(context.execution_root,'actual.log');fs.writeFileSync(log,'content assertion passed');
 result.execution_results=[{check_id:'content',command:'Node content assertion',status:'passed',exit_code:0,stdout:log,stderr:'',artifacts:[log]}];result.evidence=[log];
}
if(context.stage==='review'){
 assert.equal(fs.readFileSync(path.join(root,'app.txt'),'utf8'),'delivered');
 const saved=context.receipts[context.task.id];assert.equal(saved.execution_results[0].status,'passed');
 assert.throws(()=>fs.writeFileSync(path.join(root,'reviewer-write'),'bad'));
 result.evidence=saved.evidence;
 if(context.task.id==='BUILD'&&!context.receipts['/review/BUILD']){result.action='revise';result.requests=['沿已有会话重新核对当前候选并补交真实断言结果'];}
}
fs.writeFileSync(args[args.indexOf('-o')+1],JSON.stringify(result));
`);await chmod(adapter,0o755);
  const server=spawn(binary,["--bind","127.0.0.1:0","--data-dir",path.join(root,"state")],{stdio:["ignore","pipe","pipe"]});
  let errors="";server.stderr.on("data",chunk=>{errors+=chunk;});
  t.after(async()=>{if(server.exitCode===null){const ended=new Promise(resolve=>server.once("exit",resolve));server.kill();await ended;}await rm(root,{recursive:true,force:true});});
  const url=await new Promise((resolve,reject)=>{const timer=setTimeout(()=>reject(new Error(errors)),15000);createInterface({input:server.stdout}).on("line",line=>{if(line.startsWith("Listening on ")){clearTimeout(timer);resolve(line.slice(13));}});server.on("error",reject);});
  const browser=await chromium.launch({executablePath:process.env.CHROME_BIN||"/usr/bin/google-chrome",headless:true,args:["--no-sandbox"]});t.after(()=>browser.close());
  const page=await browser.newPage({viewport:{width,height:844}});await page.goto(url);
  await page.getByRole("button",{name:"执行器",exact:true}).click();
  const settings=page.locator("#settings-dialog");
  await settings.getByLabel("可执行文件绝对路径",{exact:true}).fill(adapter);
  await settings.getByLabel("模型",{exact:true}).fill("saved-default-model");
  await settings.getByRole("button",{name:"保存",exact:true}).click();
  await waitWorkflow(path.join(root,"state/agent-settings.json"),(value)=>value.agents?.codex?.model==="saved-default-model");
  await settings.getByRole("button",{name:"关闭",exact:true}).click();
  await page.getByRole("button",{name:"新建任务",exact:true}).click();
  await page.locator('[name="task-kind"]').selectOption("agent");
  await page.getByLabel("任务名称",{exact:true}).fill("原生 AI 闭环");
  await page.getByLabel("需求",{exact:true}).fill("实现 app.txt 并独立审查后交付");
  await page.getByLabel("图片或文档",{exact:true}).setInputFiles({name:"requirements.txt",mimeType:"text/plain",buffer:Buffer.from("交付 app.txt，必须是 delivered")});
  await page.getByLabel("项目绝对路径",{exact:true}).fill(project);
  for(const role of ["worker","reviewer","referee"])await page.locator('[name="'+role+'-program"]').fill(adapter);
  await page.getByLabel("每项验收后合回原分支").check();
  await page.getByRole("button",{name:"创建",exact:true}).click();
  await page.getByRole("button",{name:"运行任务",exact:true}).click();
  await page.getByText("已完成独立验收",{exact:false}).waitFor({timeout:30000});
  assert.equal(await readFile(path.join(project,"app.txt"),"utf8"),"delivered");
  assert.match(git("log","-1","--pretty=%s"),/交付原生任务/);
  await page.reload();await page.getByText("已完成独立验收",{exact:false}).waitFor();
  await page.getByText("派单与审查记录",{exact:true}).click();
  await page.waitForFunction(()=>document.querySelector('.workflow-detail')?.textContent.includes('"done"'));
  const workflowFile=path.join(root,"state/native-runs/task-1/workflow.json");
  let saved=JSON.parse(await readFile(workflowFile,"utf8"));
  assert.equal(saved.calls,8);
  assert.equal(saved.config.attachments.length,1);
  assert.match(await readFile(saved.config.attachments[0],"utf8"),/必须是 delivered/);
  await page.getByText("需求与执行配置",{exact:true}).click();
  await page.getByText("角色配置",{exact:true}).click();
  const roles=page.locator('form').filter({has:page.getByRole("button",{name:"保存角色",exact:true})});
  await roles.locator('[name="worker-model"]').fill("configured-after-delivery");
  await roles.getByRole("button",{name:"保存角色",exact:true}).click();
  saved=await waitWorkflow(workflowFile,(value)=>value.config.worker.model==="configured-after-delivery");
  assert.equal(saved.config.worker.model,"configured-after-delivery");
  const queue=page.locator('form').filter({has:page.getByRole("button",{name:"加入后续队列",exact:true})});
  await queue.getByLabel("当前交付后执行的需求").fill("后续事项 A");await queue.getByRole("button",{name:"加入后续队列",exact:true}).click();
  await queue.getByLabel("当前交付后执行的需求").fill("后续事项 B");await queue.getByRole("button",{name:"加入后续队列",exact:true}).click();
  await page.getByRole("button",{name:"上移",exact:true}).click();
  saved=await waitWorkflow(workflowFile,(value)=>value.requirement_queue[0]?.text==="后续事项 B");
  assert.equal(saved.requirement_queue[0].text,"后续事项 B");
  await page.getByRole("button",{name:"移除",exact:true}).first().click();
  saved=await waitWorkflow(workflowFile,(value)=>value.requirement_queue.length===1);
  assert.equal(saved.requirement_queue.length,1);
  assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),true);
  await page.getByRole("button",{name:"概览",exact:true}).click();
  await page.getByRole("button",{name:"资源使用",exact:true}).click();
  await page.getByText("进程内存",{exact:false}).waitFor();
  await page.locator("#language-select").selectOption("en");
  await page.getByRole("button",{name:"Overview",exact:true}).waitFor();
  assert.equal(await page.locator("html").getAttribute("lang"),"en");
  assert.equal(await page.locator(".task-button").textContent(),"原生 AI 闭环");
  await page.reload();await page.getByRole("button",{name:"Overview",exact:true}).waitFor();
  await page.locator("#language-select").selectOption("zh-CN");
  await page.getByRole("button",{name:"概览",exact:true}).waitFor();
});
