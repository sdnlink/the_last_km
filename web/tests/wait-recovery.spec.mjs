import {openWorkspacePanel,openWorkspaceSection,openAdvancedTaskOptions,selectContentCheck} from "./form-options.mjs";
// Actual Chrome/HTTP/CLI readiness flow; controlled roles, no remote model calls.
import test from "node:test";
import assert from "node:assert/strict";
import { spawn, execFileSync } from "node:child_process";
import { createInterface } from "node:readline";
import { mkdtemp, mkdir, writeFile, readFile, rm, chmod } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
const { chromium } = await import(process.env.PLAYWRIGHT_MODULE || "playwright");
const binary=process.env.AUTO_MONITOR_WEB_BIN||path.resolve('target/debug/auto-monitor-web');
async function waitSaved(file,predicate){
  const until=Date.now()+12000;
  while(Date.now()<until){try{const value=JSON.parse(await readFile(file,'utf8'));if(predicate(value))return value;}catch(error){if(error.code!=='ENOENT')throw error;}await new Promise((resolve)=>setTimeout(resolve,20));}
  throw new Error('等待恢复检查点未保存预期状态');
}
for(const [width,scenario] of [[1100,"decision"],[390,"decision"],[1100,"settings"],[390,"settings"],[390,"ruling"],[1100,"followup"],[390,"followup"],[1100,"replan"]])test(
  scenario==="ruling"?'resume a stopped task with the Referee ruling':`${scenario} automatic recovery at ${width}px`,
  {timeout:90000},async(t)=>{
  const decision=scenario==="decision", resumeWithRuling=scenario==="ruling", followup=scenario==="followup", operatorReplan=scenario==="replan";
  const decisionCondition='请确认 D01–D12：循环追加位置、圈数、状态和奖励；异常地图、零步奖励、回退奖励、单 active、归档重置、完成后延长、当前比例和全部清除。请补充 macOS/Xcode 执行通道、签名及 iPhone/Watch 条件，T-3 后重新审核检查和覆盖率方案。';
  const root=await mkdtemp(path.join(tmpdir(),'native-wait-browser-')), project=path.join(root,'project'), data=path.join(root,'state');
  await mkdir(project);
  const git=(...args)=>execFileSync('git',['-C',project,...args],{encoding:'utf8',stdio:'pipe'});
  git('init','-b','main');git('config','user.name','等待恢复测试');git('config','user.email','test@localhost');
  await writeFile(path.join(project,'README.md'),'original');git('add','.');git('commit','-m','初始化等待恢复测试');
  if (followup) {
    await writeFile(path.join(project,'runner.example.json'),'{}\n');
    await writeFile(path.join(project,'.gitignore'),'/runner.local.json\n');
    git('add','runner.example.json','.gitignore');git('commit','-m','登记本地验收配置');
  }
  const program=path.join(root,'role.cjs');
  await writeFile(program,`#!${process.execPath}
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict');
const {spawnSync}=require('node:child_process');
const args=process.argv.slice(2),text=args.at(-1)==='-'?fs.readFileSync(0,'utf8'):args.at(-1);
const context=JSON.parse(text.slice(text.indexOf('本轮输入：')+'本轮输入：'.length).split(String.fromCharCode(10))[0]),report=context.report_template;
const ruling='裁判结论：修订输出要求，交付 app.txt';
const replan='保留当前候选，重新安排 app.txt 的实施和独立只读验证';
const contract=(id,verify)=>({id,module_id:'main',file:'app.txt',symbol:'deliver',objective:'实现并验证交付',inputs:'需求',outputs:'app.txt',boundaries:['仅 app.txt'],verification:['Given 需求 | When 执行 | Then app.txt 为 delivered'],depends_on:verify?['BUILD']:[],delivery_scope:verify?'requirement':'function',criterion_ids:verify?['main:1','req:1:1']:['main:1'],check_ids:['check:1'],test_files:[],edit_files:verify?[]:['app.txt'],dispatch_requirements:verify?null:{workspace:'project_worktree',tests:[]},publication_check_ids:[],review_test:null,...(verify?{kind:'verification',publication_source_task:null}:{})});
if(context.stage==='plan'){
 if(context.agent.model==='before-wait'&&!context.requirement.includes('D01：确认方案2')){
  report.action='wait';
  report.blockers=['当前浏览器执行器不可用'];
  report.wait_condition=${JSON.stringify(decision?decisionCondition:'等待角色配置更新')};
  report.wait_probe={kind:'configuration_changed'};
 }
 else {
  if(context.agent.model==='operator-replan'&&context.receipts['/recovery/operator-replan']){
   assert.equal(context.receipts['/recovery/operator-replan'].request,replan);
   assert.equal(context.read_only,true);
  }
  report.plan=[contract('BUILD',false),contract('VERIFY',true)];
  if(context.receipts['/recovery/operator-replan'])report.plan[1].verification=['Given 已交付 app.txt | When 独立读取 | Then 文件内容为 delivered'];
 }
}
if(context.stage==='execute'){
 if(context.agent.model==='waiting-for-ruling'&&!context.requirement.includes(ruling))process.exit(9);
 if(context.agent.model==='operator-replan'&&!context.receipts['/recovery/operator-replan'])process.exit(9);
 if(context.task.id==='BUILD')fs.writeFileSync(path.join(context.workspace,'app.txt'),'delivered');
 const check=spawnSync(process.execPath,['--test','tests/delivery.test.cjs'],{cwd:context.workspace,encoding:'utf8'});
 assert.equal(check.status,0,check.stdout||check.stderr);
 const log=path.join(context.execution_root,'actual.log');fs.writeFileSync(log,check.stdout);
 report.execution_results=[{check_id:'check:1',command:'node --test tests/delivery.test.cjs',status:'passed',exit_code:check.status,stdout:log,stderr:'',artifacts:[log]}];report.evidence=[log];
}
if(context.stage==='review'){
 assert.equal(fs.readFileSync(path.join(context.workspace,'app.txt'),'utf8'),'delivered');
 report.evidence=context.receipts[context.task.id].evidence;
 if(context.task.id==='BUILD'&&context.agent.model==='followup'){
  const source=context.repositories.main.source_root,config=path.join(source,'runner.local.json');
  if(!fs.existsSync(config)){
   report.action='wait';report.blockers=['缺少本地验收配置'];report.wait_condition='等待本地验收配置';
   report.wait_probe={kind:'path_exists',repository:'main',location:'source',path:'runner.local.json'};
  }else assert.equal(fs.readFileSync(config,'utf8'),fs.readFileSync(path.join(source,'runner.example.json'),'utf8'));
 }
}
if(context.stage==='recover'){
 report.action='wait';
 report.summary=ruling;
 report.blockers=[ruling];
 report.wait_condition='等待用户将裁判结论补充到任务需求';
 report.wait_probe={kind:'configuration_changed'};
}
fs.writeFileSync(args[args.indexOf('-o')+1],JSON.stringify(report));
`);await chmod(program,0o755);
  const server=spawn(binary,['--bind','127.0.0.1:0','--data-dir',data],{stdio:['ignore','pipe','pipe']});let errors='';server.stderr.on('data',(chunk)=>{errors+=chunk;});
  t.after(async()=>{if(server.exitCode===null){const ended=new Promise((resolve)=>server.once('exit',resolve));server.kill();await ended;}await rm(root,{recursive:true,force:true});});
  const url=await new Promise((resolve,reject)=>{const timer=setTimeout(()=>reject(new Error(errors)),12000);createInterface({input:server.stdout}).on('line',(line)=>{if(line.startsWith('Listening on ')){clearTimeout(timer);resolve(line.slice(13));}});server.on('error',reject);});
  const browser=await chromium.launch({executablePath:process.env.CHROME_BIN||'/usr/bin/google-chrome',headless:true,args:['--no-sandbox']});
  const page=await browser.newPage({viewport:{width,height:844}});
  t.after(async()=>{try{if(process.env.AUTO_MONITOR_UI_SCREENSHOTS){await mkdir(process.env.AUTO_MONITOR_UI_SCREENSHOTS,{recursive:true});await writeFile(path.join(process.env.AUTO_MONITOR_UI_SCREENSHOTS,`waiting-${scenario}-coverage-${width}.json`),JSON.stringify(await page.coverage.stopJSCoverage()));}}finally{await browser.close();}});
  if(process.env.AUTO_MONITOR_UI_SCREENSHOTS)await page.coverage.startJSCoverage({resetOnNavigation:false});
  await page.goto(url);
  await page.getByRole('button',{name:'新建任务',exact:true}).click();await page.locator('[name="task-kind"]').selectOption('agent');await openAdvancedTaskOptions(page);
  await page.getByLabel('交付类型',{exact:true}).selectOption('documentation');
  await page.getByLabel('任务名称',{exact:true}).fill('等待恢复闭环');await page.getByLabel('需求',{exact:true}).fill('恢复后交付 app.txt');
  await page.getByLabel('项目绝对路径',{exact:true}).fill(project);
  await selectContentCheck(page,project);
  for(const role of ['worker','reviewer','referee']){await page.locator('[name="'+role+'-program"]').fill(program);await page.locator('[name="'+role+'-model"]').fill(followup?'followup':resumeWithRuling?'waiting-for-ruling':operatorReplan?'operator-replan':'before-wait');}
  await page.getByText('每个派单验收交付后立即提交并合入 main',{exact:true}).waitFor();
  await page.getByRole('button',{name:'创建',exact:true}).click();
  if (followup) {
    const monitor = page.getByRole('region',{name:'监控与恢复',exact:true});
    const panel = monitor.locator('.recovery-followup');
    await openWorkspacePanel(page,page.locator('.recovery-followup'));
    await panel.getByRole('status').getByText('本地配置自动恢复已关闭',{exact:true}).waitFor();
    await panel.getByLabel('模板文件',{exact:true}).fill('runner.example.json');
    await panel.getByLabel('目标配置',{exact:true}).fill('not-ignored.json');
    await panel.getByRole('button',{name:'保存并启用',exact:true}).click();
    await panel.getByRole('alert').getByText(/Git 已忽略/).waitFor();
    await panel.getByLabel('目标配置',{exact:true}).fill('runner.local.json');
    await panel.getByRole('button',{name:'保存并启用',exact:true}).click();
    await panel.getByRole('status').getByText('本地配置自动恢复已启用',{exact:true}).waitFor();
    await page.reload();
    await page.locator('#task-list [data-task-id="task-1"]').click();
    await openWorkspacePanel(page,page.locator('.recovery-followup'));
    assert.equal(await panel.getByLabel('目标配置',{exact:true}).inputValue(),'runner.local.json');
    await page.getByRole('button',{name:'运行任务',exact:true}).click();
    await page.locator('.task-button[aria-pressed="true"][data-task-state="Succeeded"]').waitFor({timeout:45000});
    await panel.getByText(/配置已补齐.*runner.local.json/).waitFor();
    await panel.getByText('等待本地验收配置',{exact:true}).waitFor();
    assert.equal(await readFile(path.join(project,'runner.local.json'),'utf8'),'{}\n');
    assert.equal(await readFile(path.join(project,'app.txt'),'utf8'),'delivered');
    await panel.getByRole('button',{name:'关闭自动修复',exact:true}).click();
    await panel.getByRole('status').getByText('本地配置自动恢复已关闭',{exact:true}).waitFor();
    return;
  }
  await page.getByRole('button',{name:'运行任务',exact:true}).click();
  const workflowFile=path.join(data,'native-runs/task-1/workflow.json');
  if(operatorReplan){
    const button=page.getByRole('button',{name:'重新规划并继续',exact:true});
    await button.waitFor();
    const before=JSON.parse(await readFile(workflowFile,'utf8'));
    const request='保留当前候选，重新安排 app.txt 的实施和独立只读验证';
    const endpoint=`${url}/api/tasks/task-1/replan-recovery`;
    const stale=await page.request.post(endpoint,{headers:{Origin:url},data:{revision:'stale',request}});
    assert.equal(stale.status(),409);
    await button.click();
    const dialog=page.getByRole('dialog',{name:'重新规划并继续',exact:true});
    await dialog.getByRole('button',{name:'取消',exact:true}).click();
    await page.locator('.task-toolbar').getByRole('button',{name:'AI 对话',exact:true}).click();
    const chat=page.getByRole('region',{name:'AI 对话记录',exact:true});
    assert.equal(await page.getByRole('button',{name:'重新规划任务',exact:true}).count(),0);
    assert.equal(await button.count(),1);
    await button.click();
    assert.equal(await dialog.evaluate(n=>n.matches(':modal')),false);
    await dialog.getByLabel('给 Reviewer 的规划修正要求',{exact:true}).fill('保留规划草稿');
    await dialog.getByRole('button',{name:'取消',exact:true}).click();
    await page.locator('.task-toolbar').getByRole('button',{name:'AI 对话',exact:true}).click();
    assert.equal(await page.getByRole('button',{name:'重新规划任务',exact:true}).count(),0);
    assert.equal(await button.count(),1);
    await button.click();
    assert.equal(await dialog.getByLabel('给 Reviewer 的规划修正要求',{exact:true}).inputValue(),'保留规划草稿');
    await dialog.getByLabel('给 Reviewer 的规划修正要求',{exact:true}).fill(request);
    const saved=page.waitForResponse(response=>response.url()===endpoint);
    await dialog.getByRole('button',{name:'保存并继续',exact:true}).click();
    const res=await saved;
    assert.equal(res.ok(),true,await res.text());
    const transition=await res.json();
    assert.equal(transition.phase,'plan');
    assert.equal(transition.calls,before.calls);
    const audit=JSON.parse(await readFile(path.join(path.dirname(workflowFile),transition.audit),'utf8'));
    assert.equal(audit.stage,'waiting');
    assert.deepEqual(audit.binding,before.binding);
    await page.locator('.task-button[data-task-state="Succeeded"]').waitFor({timeout:30000});
    const after=JSON.parse(await readFile(workflowFile,'utf8'));
    assert.equal(after.binding.input_revision,before.binding.input_revision);
    assert.equal(after.config.requirement,before.config.requirement);
    assert.ok(after.calls>before.calls);
    assert.equal(await readFile(path.join(project,'app.txt'),'utf8'),'delivered');
    return;
  }
  if(resumeWithRuling){
    const ruling='裁判结论：修订输出要求，交付 app.txt';
    await page.getByRole('region',{name:'阻塞原因',exact:true}).getByText(ruling,{exact:true}).waitFor();
    await page.getByRole('button',{name:'停止自动恢复',exact:true}).click();
    await page.getByRole('button',{name:'恢复任务',exact:true}).waitFor();
    const before=JSON.parse(await readFile(workflowFile,'utf8'));
    await page.reload();
    await page.locator('#task-list [data-task-id="task-1"]').click();
    const composer=page.getByRole('form',{name:'更新任务需求',exact:true});
    const input=composer.getByLabel('补充或调整的需求',{exact:true});
    const apply=composer.getByRole('button',{name:'应用并继续开发',exact:true});
    await input.fill(ruling);
    await page.route('**/api/tasks/task-1/directions',route=>route.fulfill({status:503,body:'模拟保存连接中断'}),{times:1});
    await apply.click();
    await composer.getByRole('alert').filter({hasText:'模拟保存连接中断'}).waitFor();
    assert.equal(await input.inputValue(),ruling);
    await apply.click();
    await page.locator('.task-button[aria-pressed="true"][data-task-state="Succeeded"]').waitFor({timeout:30000});
    const after=JSON.parse(await readFile(workflowFile,'utf8'));
    assert.equal(after.config.requirement.split(ruling).length,2);
    assert.notEqual(after.binding.input_revision,before.binding.input_revision);
    assert.equal(after.binding.run_id,before.binding.run_id);
    assert.ok(after.calls>before.calls);
    assert.equal(after.requirement_queue.length,0);
    assert.equal(await readFile(path.join(project,'app.txt'),'utf8'),'delivered');
    return;
  }
  if(decision){
    await waitSaved(workflowFile,state=>state.calls===1);
    const composer=page.getByRole('form',{name:'更新任务需求',exact:true});
    await page.getByRole('heading',{name:'更新任务需求',exact:true}).waitFor();
    await page.getByRole('button',{name:'查看待补充事项',exact:true}).click();
    const pending=page.getByRole('region',{name:'待补充事项',exact:true});
    await pending.getByText(decisionCondition,{exact:true}).waitFor();
    assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),true);
    if(process.env.AUTO_MONITOR_UI_SCREENSHOTS){await mkdir(process.env.AUTO_MONITOR_UI_SCREENSHOTS,{recursive:true});await page.screenshot({path:path.join(process.env.AUTO_MONITOR_UI_SCREENSHOTS,`waiting-decision-${width}.png`)});}
    await pending.getByRole('button',{name:'填写决定与环境',exact:true}).click();
    assert.equal(await composer.getByLabel('补充或调整的需求',{exact:true}).evaluate(node=>node===document.activeElement),true);
    await openWorkspaceSection(page,'开发方案与验收确认');
    await page.getByText('当前任务通过补充需求确认业务决定，尚无待确认的执行方案。',{exact:true}).waitFor();
    assert.equal(await page.getByRole('button',{name:'确认方案并继续',exact:true}).count(),0);
    const text='D01：确认方案2；按提案数值预期验收。环境仅用于本地受控回归。';
    await composer.getByLabel('补充或调整的需求',{exact:true}).fill(text);
    await page.route('**/api/tasks/task-1/directions',route=>route.fulfill({status:503,body:'模拟决定保存失败'}),{times:1});
    await composer.getByRole('button',{name:'应用并继续开发',exact:true}).click();
    await composer.getByRole('alert').filter({hasText:'模拟决定保存失败'}).waitFor();
    assert.equal(await composer.getByLabel('补充或调整的需求',{exact:true}).inputValue(),text);
    assert.equal(JSON.parse(await readFile(workflowFile,'utf8')).calls,1);
    await composer.getByRole('button',{name:'应用并继续开发',exact:true}).click();
    await page.locator('.task-button[data-task-state="Succeeded"]').waitFor({timeout:30000});
    const saved=JSON.parse(await readFile(workflowFile,'utf8'));
    assert.ok(saved.config.requirement.includes(text));
    assert.equal(saved.requirement_queue.length,0);
    assert.equal(await readFile(path.join(project,'app.txt'),'utf8'),'delivered');
    await page.reload();await page.locator('#task-list [data-task-id="task-1"]').click();
    await page.getByRole('heading',{name:'更新任务需求',exact:true}).waitFor();
    assert.equal(await page.getByRole('button',{name:'查看待补充事项',exact:true}).isVisible(),false);
    assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),true);
    return;
  }
  await waitSaved(workflowFile,(state)=>state.calls===1);
  const action=width===1100?'暂停自动恢复':'停止自动恢复';
  await page.getByRole('button',{name:action,exact:true}).waitFor();
  const blocker=page.getByRole('region',{name:'阻塞原因',exact:true});
  await blocker.getByText('需求规划',{exact:true}).waitFor();
  await blocker.getByText('当前浏览器执行器不可用',{exact:true}).waitFor();
  await blocker.getByText('等待角色配置更新',{exact:true}).waitFor();
  await blocker.getByRole('button',{name:'打开项目预览',exact:true}).click();
  await page.getByRole('tabpanel',{name:'浏览器',exact:true}).waitFor();
  await page.getByRole('tab',{name:'执行',exact:true}).click();
  await blocker.getByRole('button',{name:'查看原始日志',exact:true}).click();
  assert.match(await page.locator('[data-agent-task-id="task-1"] .execution-summary').textContent(),/下次探测/);
  await page.getByRole('button',{name:action,exact:true}).click();
  await page.getByRole('button',{name:'恢复任务',exact:true}).waitFor();
  assert.equal(JSON.parse(await readFile(workflowFile,'utf8')).calls,1);
  await page.reload();await page.locator('#task-list [data-task-id="task-1"]').click();
  await page.getByRole('button',{name:'恢复任务',exact:true}).click();
  await page.getByRole('button',{name:action,exact:true}).waitFor();
  let state=JSON.parse(await readFile(workflowFile,'utf8'));assert.equal(state.calls,2);
  await openWorkspaceSection(page,'角色配置');
  const roles=page.locator('form').filter({has:page.getByRole('button',{name:'保存角色',exact:true})});
  await roles.locator('[name="reviewer-model"]').fill('after-wait');await roles.getByRole('button',{name:'保存角色',exact:true}).click();
  await page.locator('.task-button[aria-pressed="true"][data-task-state="Succeeded"]').waitFor({timeout:30000});
  state=JSON.parse(await readFile(workflowFile,'utf8'));assert.equal(state.calls,8);
  assert.equal(await readFile(path.join(project,'app.txt'),'utf8'),'delivered');assert.match(git('log','-1','--pretty=%s'),/交付原生任务/);
});
