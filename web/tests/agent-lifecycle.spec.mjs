import {openAppSettingsPage} from "./form-options.mjs";
import {selectContentCheck} from "./form-options.mjs";
import {openWorkspaceSection} from "./form-options.mjs";
import {openAdvancedTaskOptions} from "./form-options.mjs";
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
for (const width of [1100,390]) test(`native AI requirement to reviewed Git delivery at ${width}px`,{timeout:120000},async(t)=>{
  const root=await mkdtemp(path.join(tmpdir(),"native-agent-browser-"));
  const project=path.join(root,"project");await mkdir(project);
  const git=(...args)=>execFileSync("git",["-C",project,...args],{encoding:"utf8"});
  git("init","-b","main");git("config","user.name","原生测试");git("config","user.email","test@localhost");
  await writeFile(path.join(project,"README.md"),"initial");git("add",".");git("commit","-m","初始化测试项目");
  const apiProject=path.join(root,"api project");await mkdir(apiProject);
  const apiGit=(...args)=>execFileSync("git",["-C",apiProject,...args],{encoding:"utf8"});
  apiGit("init","-b","master");apiGit("config","user.name","原生测试");apiGit("config","user.email","test@localhost");
  await writeFile(path.join(apiProject,"index.html"),"<h1>API preview</h1>");apiGit("add",".");apiGit("commit","-m","初始化接口仓库");
  const adapter=path.join(root,"role.cjs");
  await writeFile(adapter,`#!${process.execPath}
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict');
const args=process.argv.slice(2);const text=args[args.length-1]==='-'?fs.readFileSync(0,'utf8'):args[args.length-1];
const context=JSON.parse(text.slice(text.indexOf('本轮输入：')+'本轮输入：'.length).split(String.fromCharCode(10))[0]);
assert.ok(Array.isArray(context.skills),'native CLI prompt must include selected skills');
for(const skill of context.skills){assert.ok(skill.guidance.startsWith('#'));assert.equal(skill.sha256.length,64);}
if(['plan','coverage'].includes(context.stage))assert.ok(context.skills.some((skill)=>skill.name==='task-decomposition'));
if(context.stage==='review')assert.ok(context.skills.some((skill)=>skill.name==='review-evidence'));
if(context.stage==='execute'&&context.task.kind==='verification')assert.ok(context.skills.some((skill)=>skill.name==='task-recovery'));
const result=context.report_template;const root=context.workspace;
assert.equal(context.agent.model,'saved-default-model');
const contract=(id,verification)=>({id,module_id:'main',file:'app.txt',symbol:'deliver',objective:'交付行为',inputs:'需求',outputs:'交付文件',boundaries:['仅 app.txt'],verification:['Given 需求 | When 运行 | Then app.txt 是 delivered'],depends_on:verification?['BUILD']:[],delivery_scope:verification?'requirement':'function',criterion_ids:verification?['main:1','req:1:1']:['main:1'],check_ids:['check:1'],test_files:[],edit_files:verification?[]:['app.txt'],dispatch_requirements:verification?null:{workspace:'project_worktree',tests:[]},publication_check_ids:[],review_test:null,...(verification?{kind:'verification',publication_source_task:null}:{})});
if(context.stage==='plan'){
 assert.equal(context.acceptance_catalog.modules[0].criteria[0].id,'data:1');
 assert.equal(context.acceptance_catalog.requirements[0].criterion_id,'req:r-data:1');
 const api={...contract('API',false),repository:'api',module_id:'data',delivery_scope:'module',criterion_ids:['data:1']};
 const client={...contract('BUILD',false),module_id:'client',delivery_scope:'module',criterion_ids:['client:1'],depends_on:['API']};
 const verify={...contract('VERIFY',true),module_id:'client',criterion_ids:['client:1','req:r-data:1','req:r-client:1']};
 result.plan=[api,client,verify];
}

if(context.stage==='coverage')result.action='accept';
if(context.stage==='execute'){
 if(args.includes('resume'))assert.ok(args.indexOf('--add-dir')<args.indexOf('resume'),'Codex exec root options must precede resume');
 console.log(JSON.stringify({type:'thread.started',thread_id:'00000000-0000-4000-8000-000000000001'}));
 console.log('概览 · 1 个任务');
 if(context.task.id==='BUILD'||context.task.id==='API')fs.writeFileSync(path.join(root,'app.txt'),'delivered');
 assert.equal(fs.readFileSync(path.join(root,'app.txt'),'utf8'),'delivered');
 const other=context.repository_id==='api'?context.repositories.main.workspace:context.repositories.api.workspace;assert.throws(()=>fs.writeFileSync(path.join(other,'forbidden-write'),'bad'));
 if(context.task.id==='VERIFY')assert.equal(fs.readFileSync(path.join(context.repositories.api.workspace,'app.txt'),'utf8'),'delivered');
 const log=path.join(context.execution_root,'actual.log');fs.writeFileSync(log,'content assertion passed');
 result.execution_results=[{check_id:'check:1',command:context.checks['check:1'],status:'passed',exit_code:0,stdout:log,stderr:'',artifacts:[log,path.join(root,'app.txt')]}];result.evidence=[log];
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
  const page=await browser.newPage({viewport:{width,height:844}});page.setDefaultTimeout(12000);
  await page.route("**/api/service/config",async(route)=>{
    const response=await route.fetch();const config=await response.json();
    config.agent_catalog.paseo_backends=[{id:"claude",models:[{id:"daemon-test-model"}]}];
    config.agent_catalog.models.claude={models:[{id:"native-test-model"}]};
    await route.fulfill({response,json:config});
  });
  await page.goto(url);
  await page.getByRole("button",{name:"应用设置",exact:true}).click();
  const settings=page.locator("#settings-dialog");
  await settings.getByLabel("可执行文件绝对路径",{exact:true}).fill(adapter);
  await settings.getByText("覆盖 CLI 默认配置（可选）",{exact:true}).click();
  await settings.getByLabel("模型",{exact:true}).fill("saved-default-model");
  await settings.getByRole("button",{name:"保存",exact:true}).click();
  await waitWorkflow(path.join(root,"state/agent-settings.json"),(value)=>value.agents?.codex?.model==="saved-default-model");
  await settings.getByRole("button",{name:"关闭",exact:true}).click();
  await page.getByRole("button",{name:"新建任务",exact:true}).click();
  await page.locator('[name="task-kind"]').selectOption("agent");await openAdvancedTaskOptions(page);
  await page.getByLabel("交付类型",{exact:true}).selectOption("documentation");
  const workerProvider=page.locator('[name="worker-provider"]');
  await workerProvider.selectOption("paseo");
  await page.locator('[name="worker-backend"]').waitFor({state:"visible"});
  assert.equal(await page.locator('[name="worker-backend"]').inputValue(),"claude");
  await page.waitForFunction(()=>{
    const input=document.querySelector('[name="worker-model"]');
    return [...document.getElementById(input.getAttribute("list")).options].some((option)=>option.value==="daemon-test-model");
  });
  const suggestions=await page.locator('[name="worker-model"]').evaluate((input)=>[...document.getElementById(input.getAttribute("list")).options].map((option)=>option.value));
  assert.deepEqual(suggestions,["daemon-test-model"]);
  await page.locator('[name="worker-effort"]').selectOption("high");
  await workerProvider.selectOption("codex");
  assert.equal(await page.locator('[name="worker-backend"]').isVisible(),false);
  await page.locator('[name="worker-effort"]').selectOption("");
  await page.getByLabel("任务名称",{exact:true}).fill("原生 AI 闭环");
  await page.getByLabel("需求",{exact:true}).fill("实现 app.txt 并独立审查后交付");
  await page.getByLabel("图片或文档",{exact:true}).setInputFiles({name:"requirements.txt",mimeType:"text/plain",buffer:Buffer.from("交付 app.txt，必须是 delivered")});
  await page.getByLabel("项目绝对路径",{exact:true}).fill(project);
  for(const role of ["worker","reviewer","referee"])await page.locator('[name="'+role+'-program"]').fill(adapter);
  await page.getByText("附加仓库",{exact:true}).click();
  await page.getByLabel("仓库绑定",{exact:true}).fill(`api=${apiProject}`);
  await page.getByText('每个派单验收交付后立即提交并合入 main',{exact:true}).waitFor();
  await selectContentCheck(page,project,apiProject);
  await page.locator("#create-dialog").getByText("模块与逐条需求验收",{exact:true}).click();
  for(const [id,title,dependency] of [["data","接口模块",""],["client","客户端","data"]]){
    await page.getByRole("button",{name:"添加业务模块",exact:true}).click();
    const row=page.locator('[data-acceptance-kind="modules"]').last();
    await row.getByLabel("模块编号",{exact:true}).fill(id);
    await row.getByLabel("模块名称",{exact:true}).fill(title);
    await row.getByLabel("模块验收标准（每行一项）",{exact:true}).fill("实际交付 app.txt");
    await row.getByLabel("依赖模块编号（逗号分隔）",{exact:true}).fill(dependency);
    await row.getByLabel("检查编号（逗号分隔）",{exact:true}).fill("check:1");
  }
  for(const [id,module] of [["r-data","data"],["r-client","data,client"]]){
    await page.getByRole("button",{name:"添加需求验收项",exact:true}).click();
    const row=page.locator('[data-acceptance-kind="requirements"]').last();
    await row.getByLabel("需求编号",{exact:true}).fill(id);
    await row.getByLabel("需求验收内容",{exact:true}).fill("内容应为 delivered");
    await row.getByLabel("关联模块编号（逗号分隔）",{exact:true}).fill(module);
    await row.getByLabel("证据文件路径（每行一项）",{exact:true}).fill("app.txt");
  }

  if(process.env.AUTO_MONITOR_UI_SCREENSHOTS){
    await mkdir(process.env.AUTO_MONITOR_UI_SCREENSHOTS,{recursive:true});
    await page.locator('#create-dialog').evaluate((dialog)=>{dialog.scrollTop=0;});
    await page.screenshot({path:path.join(process.env.AUTO_MONITOR_UI_SCREENSHOTS,`create-${width}.png`)});
  }
  let releaseList;
  if(width===1100){
    let notifyBlocked;
    const blocked=new Promise((resolve)=>{notifyBlocked=resolve;});
    let holdNext=true;
    await page.route('**/api/tasks',async(route)=>{
      if(route.request().method()!=='GET'||!holdNext){await route.continue();return;}
      holdNext=false;
      const response=await route.fetch();
      await new Promise((resolve)=>{releaseList=resolve;notifyBlocked();});
      await route.fulfill({response});
    });
    await blocked;
  }
  const creationResponse=page.waitForResponse((response)=>response.request().method()==='POST'&&new URL(response.url()).pathname==='/api/tasks');
  await page.getByRole("button",{name:"创建",exact:true}).click();
  const created=await creationResponse;assert.equal(created.status(),201,await created.text());
  if(releaseList){
    await created.finished();
    await page.evaluate(()=>new Promise((resolve)=>requestAnimationFrame(()=>requestAnimationFrame(resolve))));
    try{assert.equal(await page.locator('#create-dialog').evaluate((dialog)=>dialog.open),true,'创建流程必须等待包含新任务的列表快照');}
    finally{releaseList();}
  }
  await page.waitForFunction(()=>{
    const error=document.querySelector("#create-error");
    return (error&&!error.hidden)||[...document.querySelectorAll("button")].some((button)=>button.textContent.trim()==="运行任务"&&!button.hidden);
  }).catch(async(error)=>{
    t.diagnostic(JSON.stringify(await page.evaluate(()=>({
      creationError:document.querySelector('#create-error')?.textContent,
      invalidInputs:[...document.querySelectorAll('#create-form input:invalid,#create-form textarea:invalid,#create-form select:invalid')].map((input)=>({name:input.name,message:input.validationMessage})),
      submitDisabled:document.querySelector('#create-form [type="submit"]')?.disabled,
    }))));throw error;
  });
  assert.equal(await page.locator("#create-error").isVisible(),false,await page.locator("#create-error").textContent());
  await openWorkspaceSection(page,"模块与逐条需求验收");
  assert.equal(await page.locator('.acceptance-view [data-acceptance-id] .status').filter({hasText:"待验收"}).count(),4);
  if(width===1100)await page.keyboard.press("Control+Enter");else await page.getByRole("button",{name:"运行任务",exact:true}).click();
  await page.locator('.task-button[aria-pressed="true"][data-task-state="Succeeded"]').waitFor({timeout:30000});
  assert.equal(await readFile(path.join(project,"app.txt"),"utf8"),"delivered");
  assert.match(git("log","-1","--pretty=%s"),/交付原生任务/);
  assert.equal(await readFile(path.join(apiProject,"app.txt"),"utf8"),"delivered");
  assert.equal(apiGit("symbolic-ref","--short","HEAD").trim(),"main");
  await openWorkspaceSection(page,"交付版本");
  await page.waitForFunction(()=>document.querySelector('[data-report-kind="delivery-manifest"]')?.textContent.includes('"available": true'));
  const manifest=JSON.parse(await page.locator('[data-report-kind="delivery-manifest"]').textContent());
  assert.equal(manifest.repositories.length,2);assert.equal(manifest.current,true);
  await page.reload();await page.locator('.task-button[aria-pressed="true"][data-task-state="Succeeded"]').waitFor();
  await openWorkspaceSection(page,"派单与审查记录");
  await page.waitForFunction(()=>document.querySelectorAll('.assignment-records [data-assignment-id]>.assignment-state').length===3&&[...document.querySelectorAll('.assignment-records [data-assignment-id]>.assignment-state')].every(node=>node.textContent==='已接收'));
  const originalReport=JSON.stringify(JSON.parse(await readFile(path.join(root,"state/native-runs/task-1/workflow.json"),"utf8")).deliveries);
  const workflowFile=path.join(root,"state/native-runs/task-1/workflow.json");
  let saved=JSON.parse(await readFile(workflowFile,"utf8"));
  assert.equal(saved.calls,10);
  assert.equal(saved.config.modules.length,2);
  assert.equal(saved.config.requirements.length,2);
  await openWorkspaceSection(page,"模块与逐条需求验收");
  await page.waitForFunction(()=>[...document.querySelectorAll('.acceptance-view [data-acceptance-id]>.status')].every((node)=>node.textContent==='已验收'));
  assert.equal(await page.locator('.acceptance-view [data-acceptance-id]>.status').count(),4);
  const appearanceErrors=[];page.on('pageerror',(error)=>appearanceErrors.push(String(error)));
  await openAppSettingsPage(page,'界面与导入');
  const theme=page.getByRole('button',{name:'切换深色主题',exact:true});
  await theme.click();await page.reload();await openAppSettingsPage(page,'界面与导入');
  assert.equal(await page.locator('html').getAttribute('data-theme'),'dark');
  await page.getByRole('button',{name:'切换浅色主题',exact:true}).click();await page.getByRole('button',{name:'关闭设置',exact:true}).click();
  if(width>460){
    await page.getByRole('searchbox',{name:'搜索任务',exact:true}).fill('不匹配的名称');
    assert.equal(await page.locator('.task-button:visible').count(),0);
    await page.getByRole('searchbox',{name:'搜索任务',exact:true}).fill('原生');
    assert.equal(await page.locator('.task-button:visible').count(),1);
  }
  await openWorkspaceSection(page,"模块与逐条需求验收");
  if(process.env.AUTO_MONITOR_UI_SCREENSHOTS){
    await mkdir(process.env.AUTO_MONITOR_UI_SCREENSHOTS,{recursive:true});
    await page.screenshot({path:path.join(process.env.AUTO_MONITOR_UI_SCREENSHOTS,`task-light-${width}.png`)});
    await openAppSettingsPage(page,'界面与导入');await page.getByRole('button',{name:'切换深色主题',exact:true}).click();
    await page.screenshot({path:path.join(process.env.AUTO_MONITOR_UI_SCREENSHOTS,`task-dark-${width}.png`)});
    await page.getByRole('button',{name:'切换浅色主题',exact:true}).click();await page.getByRole('button',{name:'关闭设置',exact:true}).click();
  }
  assert.deepEqual(appearanceErrors,[]);
  await openWorkspaceSection(page,"派单与审查记录");
  await page.waitForFunction(()=>document.querySelectorAll('.assignment-records [data-assignment-id]>.assignment-state').length===3&&[...document.querySelectorAll('.assignment-records [data-assignment-id]>.assignment-state')].every(node=>node.textContent==='已接收'));
  assert.equal(saved.config.attachments.length,1);
  assert.match(await readFile(saved.config.attachments[0],"utf8"),/必须是 delivered/);
  await openWorkspaceSection(page,"待处理与后续需求");
  await openWorkspaceSection(page,"预览设置");
  assert.equal(await page.getByLabel("预览仓库",{exact:true}).inputValue(),"main");
  await page.getByLabel("预览仓库",{exact:true}).selectOption("api");
  await page.getByRole("button",{name:"应用并启动",exact:true}).click();
  const previewLink=page.getByRole("link",{name:"外部打开",exact:true});await previewLink.waitFor();
  await page.frameLocator('iframe[title="项目预览"]').getByRole("heading",{name:"API preview",exact:true}).waitFor();
  const previewUrl=await previewLink.getAttribute("href");assert.notEqual(new URL(previewUrl).origin,new URL(url).origin);
  const previewPage=await browser.newPage();await previewPage.goto(previewUrl);await previewPage.getByRole("heading",{name:"API preview",exact:true}).waitFor();await previewPage.close();
  await page.getByRole("button",{name:"停止预览",exact:true}).click();
  await openWorkspaceSection(page,"角色配置");
  const roles=page.locator('form').filter({has:page.getByRole("button",{name:"保存角色",exact:true})});
  await roles.locator('[name="worker-model"]').fill("configured-after-delivery");
  await roles.getByRole("button",{name:"保存角色",exact:true}).click();
  saved=await waitWorkflow(workflowFile,(value)=>value.config.worker.model==="configured-after-delivery");
  assert.equal(saved.config.worker.model,"configured-after-delivery");
  await roles.locator('[name="worker-provider"]').selectOption("paseo");
  // Backend selection may clear an executable discovered for another provider.
  // This case saves configuration using its controlled executable; no daemon runs.
  await roles.locator('[name="worker-program"]').fill(adapter);
  await roles.locator('[name="worker-backend"]').fill("codex");
  await roles.locator('[name="worker-effort"]').selectOption("high");
  await roles.getByRole("button",{name:"保存角色",exact:true}).click();
  saved=await waitWorkflow(workflowFile,(value)=>value.config.worker.provider==="paseo");
  assert.equal(saved.config.worker.backend,"codex");
  assert.equal(saved.config.worker.reasoning_effort,"high");
  await openWorkspaceSection(page,"角色配置");
  await openWorkspaceSection(page,"角色配置");
  await roles.locator('[name="worker-backend"]').waitFor({state:"visible"});
  await page.waitForFunction(()=>[...document.querySelectorAll('[name="worker-backend"]')].some((field)=>field.value==="codex"));
  assert.equal(await roles.locator('[name="worker-effort"]').inputValue(),"high");
  await openWorkspaceSection(page,"待处理与后续需求");
  for(const text of ['后续事项 A','后续事项 B'])await page.evaluate(async text=>{const id=document.querySelector('.task-page').dataset.agentTaskId;const response=await fetch('/api/tasks/'+id+'/queue',{method:'POST',headers:{'content-type':'application/json'},body:JSON.stringify({text})});if(!response.ok)throw Error(await response.text());},text);
  await page.getByRole("button",{name:"上移",exact:true}).click();
  saved=await waitWorkflow(workflowFile,(value)=>value.requirement_queue[0]?.text==="后续事项 B");
  assert.equal(saved.requirement_queue[0].text,"后续事项 B");
  await page.getByRole("button",{name:"移除",exact:true}).first().click();
  saved=await waitWorkflow(workflowFile,(value)=>value.requirement_queue.length===1);
  assert.equal(saved.requirement_queue.length,1);
  assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),true);
  await page.getByRole("button",{name:"概览",exact:true}).click();
  if(process.env.AUTO_MONITOR_UI_SCREENSHOTS)await page.screenshot({path:path.join(process.env.AUTO_MONITOR_UI_SCREENSHOTS,`overview-${width}.png`)});
  await page.getByRole("button",{name:"资源使用",exact:true}).click();
  await page.getByRole("status").filter({hasText:/^进程内存 /}).waitFor();
  await openAppSettingsPage(page,"界面与导入");await page.locator("#language-select").selectOption("en");await page.locator(".settings-center-close").click();
  await page.getByRole("button",{name:"Overview",exact:true}).waitFor();
  await page.getByText("Tasks: 1 · Running: 0 · Accepted deliveries: 3",{exact:true}).waitFor();
  assert.equal(await page.locator("html").getAttribute("lang"),"en");
  assert.equal(await page.locator(".task-button .task-name").textContent(),"原生 AI 闭环");
  await page.locator(".task-button").click();
  await page.getByRole("tab",{name:"Execution",exact:true}).click();await page.getByRole("menuitemradio",{name:"Raw logs and reviews",exact:true}).click();await page.getByText(/Calls: 10 · \d+ s/).waitFor();
  await page.locator('[name="text"]').first().fill("概览 · 1 个任务");
  await page.waitForTimeout(50);
  assert.equal(await page.locator('[name="text"]').first().inputValue(),"概览 · 1 个任务");
  assert.equal(JSON.stringify(JSON.parse(await readFile(workflowFile,"utf8")).deliveries),originalReport);
  assert.match(await page.locator('.log-output.stdout').textContent(),/概览 · 1 个任务/);
  await page.reload();await page.getByRole("button",{name:"Overview",exact:true}).waitFor();
  await page.locator("#agent-settings").click();await page.locator(".settings-center-nav").getByRole("button",{name:"Appearance and import",exact:true}).click();await page.locator("#language-select").selectOption("zh-CN");await page.locator(".settings-center-close").click();
  await page.getByRole("button",{name:"概览",exact:true}).waitFor();
});
