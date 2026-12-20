import test from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { createInterface } from 'node:readline';
import { chmod, copyFile, mkdir, mkdtemp, readFile, readdir, rm, symlink, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { openAdvancedTaskOptions } from './form-options.mjs';

const { chromium } = await import(process.env.PLAYWRIGHT_MODULE || 'playwright');
const web = process.env.AUTO_MONITOR_WEB_BIN || path.resolve('target/debug/auto-monitor-web');

async function assertOpened(log, expected) {
  for (let attempt=0;attempt<60;attempt++) {
    if (await readFile(log,'utf8').catch(()=>null)===expected) return;
    await delay(50);
  }
  assert.equal(await readFile(log,'utf8'),expected);
}

function roleSource(node) {
  return `#!${node}
const fs=require('node:fs'), path=require('node:path'), assert=require('node:assert/strict');
const args=process.argv.slice(2), text=args.at(-1)==='-'?fs.readFileSync(0,'utf8'):args.at(-1);
const ctx=JSON.parse(text.split('本轮输入：')[1].split('\\n')[0]), report=ctx.report_template;
const svg='<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 80"><rect width="80" height="60" fill="#08785e"/></svg>';
const conceptFiles=['design/信息架构与页面清单.md','design/方案对比.md','design/用户流程.mmd',...['A','B'].map(id=>'design/demo/home/方案'+id+'/线框/demo-home-v1.svg')];
const finalFiles=['design/设计规范.md','design/组件清单.md','design/demo/home/交互说明.md',...['A','B'].map(id=>'design/demo/home/方案'+id+'/视觉/demo-home-v1.svg')];
function assignment(id,module,files,scope,deps,criteria){
 const verify=scope!=='function';
 const item={id,module_id:module,file:files[0],symbol:'design',objective:'设计首页',inputs:'用户需求',outputs:'设计图纸',boundaries:['仅 design/'],verification:['Given 需求 | When 阅读图纸 | Then 可选择方案'],depends_on:deps,delivery_scope:scope,criterion_ids:criteria,check_ids:['design:artifacts'],test_files:[],edit_files:verify?[]:files,dispatch_requirements:verify?null:{workspace:'project_worktree',tests:[]},publication_check_ids:[],review_test:null};
 if(verify){item.kind='verification';item.publication_source_task=null;}
 return item;
}
function file(name,value){const file=path.join(ctx.workspace,name);fs.mkdirSync(path.dirname(file),{recursive:true});fs.writeFileSync(file,value);}
assert.equal(ctx.task_type,'design');
if(ctx.stage==='plan'){
 assert.equal(ctx.design_brief.audience,'开发者');
 assert.throws(()=>file('outside-plan.md','escape'));
 report.summary='已核对项目结构，source.js 为现有界面入口';
 report.requests=['补充首页的品牌配色'];
 report.spec=['concept:1','design-delivery:1','req:1:1'].map((criterion_id,i)=>({id:'R'+(i+1),criterion_id,requirement:'提交独立设计产物',acceptance:'核对页面、备选方案及视觉稿',check_ids:['design:artifacts']}));
}else if(ctx.stage==='plan_assignments'){
 report.plan=[assignment('DRAW','concept',conceptFiles,'function',[],['concept:1']),assignment('OPTIONS','concept',conceptFiles,'module',['DRAW'],['concept:1']),assignment('VISUAL','design-delivery',finalFiles,'function',['OPTIONS'],['design-delivery:1']),assignment('ACCEPT','design-delivery',finalFiles,'module',['VISUAL'],['design-delivery:1']),assignment('FINAL','design-delivery',finalFiles,'requirement',['OPTIONS','ACCEPT'],['concept:1','design-delivery:1','req:1:1'])];
}else if(ctx.stage==='execute'){
 assert.equal(args[args.indexOf('-C')+1],ctx.execution_root);
 const writeRoots=args.flatMap((arg,index)=>arg==='--add-dir'?[args[index+1]]:[]);
 assert.deepEqual(writeRoots,ctx.read_only?[ctx.execution_root]:[ctx.execution_root,path.join(ctx.workspace,'design')]);
 assert.throws(()=>file('source.js','modified'));
 assert.throws(()=>file('untracked.md','escape'));
 if(ctx.task.id==='DRAW'){
  for(const name of conceptFiles)file(name,name.endsWith('.svg')?svg:name.endsWith('.mmd')?'flowchart TD\\n  A --> B\\n':'# 备选方案\\n');
 }else if(ctx.task.id==='VISUAL'){
  assert.equal(ctx.design_selection.option,'方案B');
  for(const name of finalFiles.filter(name=>!name.includes('方案A')))file(name,name.endsWith('.svg')?svg:'# 已选择方案 B\\n');
 }else{
  assert.throws(()=>file('design/forbidden.md','validation is read only'));
 }
 report.claims=ctx.workflow_contract.requirements.map(req=>({ref_requirement:req.id,implementation:'核对 design 图纸',verification:'内置图纸检查及只读审查'}));
}else if(ctx.stage==='review'){
 assert.ok(['OPTIONS','FINAL'].includes(ctx.task.id),'中间设计派单应由内置检查验收');
 assert.equal(ctx.workflow_contract.verification.passed,true);
}
fs.writeFileSync(args[args.indexOf('-o')+1],JSON.stringify(report));
`;
}

for (const gitRepo of [false, true]) test(`interface design in a ${gitRepo ? 'Git' : 'plain'} folder without Git on PATH`, {timeout: 90000}, async t => {
  const root = await mkdtemp(path.join(tmpdir(),'native-design-browser-'));
  const project = path.join(root,'project');
  const state = path.join(root,'state');
  const tools = path.join(root,'private');
  await mkdir(project);
  await mkdir(tools);
  await writeFile(path.join(project,'source.js'),'original\n');
  const hostGit = execFileSync('sh',['-c','command -v git'],{encoding:'utf8'}).trim();
  const privateGit = path.join(tools,'git');
  await copyFile(process.env.AUTO_MONITOR_TEST_PRIVATE_GIT||hostGit,privateGit);
  await chmod(privateGit,0o755);
  await symlink('git',path.join(tools,'git-upload-pack'));
  const git = (...args) => execFileSync(hostGit,['-C',project,...args],{encoding:'utf8',stdio:'pipe'}).trim();
  if (gitRepo) {
    git('init','-b','main');git('config','user.name','设计任务验收');git('config','user.email','test@localhost');
    git('add','.');git('commit','-m','初始化设计任务验收');
  }
  const program = path.join(root,'role.cjs');
  await writeFile(program,roleSource(process.execPath),{mode:0o755});
  const noGitPath = path.join(root,'empty-path');
  await mkdir(noGitPath);
  const openedDirectory=path.join(root,'opened-directory');
  await writeFile(path.join(noGitPath,'xdg-open'),`#!${process.execPath}
require('node:fs').writeFileSync(${JSON.stringify(openedDirectory)},process.argv[2]);
`,{mode:0o755});
  const server=spawn(web,['--bind','127.0.0.1:0','--data-dir',state],{env:{...process.env,PATH:noGitPath,AUTO_MONITOR_PRIVATE_GIT:privateGit},stdio:['ignore','pipe','pipe']});
  let errors='';server.stderr.on('data',chunk=>errors+=chunk);
  t.after(async()=>{if(server.exitCode===null){const exit=new Promise(resolve=>server.once('exit',resolve));server.kill();await exit;}if(process.env.AUTO_MONITOR_KEEP_DESIGN_TEST==='1')t.diagnostic(root);else await rm(root,{recursive:true,force:true});});
  const url=await new Promise((resolve,reject)=>{const timer=setTimeout(()=>reject(Error(errors)),15000);createInterface({input:server.stdout}).on('line',line=>{if(line.startsWith('Listening on ')){clearTimeout(timer);resolve(line.slice(13));}});server.on('error',reject);});
  const browser=await chromium.launch({executablePath:process.env.CHROME_BIN||'/usr/bin/google-chrome',headless:true,args:['--no-sandbox']});
  let page;
  t.after(async()=>{if(page&&process.env.AUTO_MONITOR_UI_SCREENSHOTS){await mkdir(process.env.AUTO_MONITOR_UI_SCREENSHOTS,{recursive:true});await writeFile(path.join(process.env.AUTO_MONITOR_UI_SCREENSHOTS,`design-menu-coverage-${gitRepo?'git':'plain'}.json`),JSON.stringify(await page.coverage.stopJSCoverage()));}await browser.close();});
  page=await browser.newPage({viewport:{width:gitRepo?390:1100,height:900}});
  if(process.env.AUTO_MONITOR_UI_SCREENSHOTS)await page.coverage.startJSCoverage({resetOnNavigation:false});
  page.setDefaultTimeout(12000);
  await page.goto(url);
  await page.getByRole('button',{name:'新建任务',exact:true}).click();
  await page.locator('[name="task-kind"]').selectOption('agent');
  await openAdvancedTaskOptions(page);
  await page.getByLabel('交付类型',{exact:true}).selectOption('design');
  await page.getByLabel('目标用户',{exact:true}).fill('开发者');
  await page.getByLabel('设备与分辨率',{exact:true}).fill('1440x900 / 390px');
  await page.getByLabel('任务名称',{exact:true}).fill('首页设计');
  await page.getByLabel('需求',{exact:true}).fill('提供两种首页方案');
  await page.getByLabel('项目绝对路径',{exact:true}).fill(root);
  await page.getByRole('button',{name:'选择目录',exact:true}).click();
  const picker=page.getByRole('dialog',{name:'选择项目目录'});
  await picker.getByLabel('搜索当前目录下的路径',{exact:true}).fill('project');
  await picker.getByRole('button',{name:project,exact:true}).click();
  await picker.getByRole('button',{name:'使用此目录',exact:true}).click();
  assert.equal(await page.getByLabel('项目绝对路径',{exact:true}).inputValue(),project);
  for(const role of ['worker','reviewer','referee'])await page.locator('[name="'+role+'-program"]').fill(program);
  await page.getByRole('button',{name:'创建',exact:true}).click();
  const task=page.getByRole('button',{name:'首页设计',exact:true});
  await task.click({button:'right'});
  const directories=page.getByRole('menu',{name:'任务操作',exact:true});
  await directories.getByText(project,{exact:true}).waitFor();
  const projectOpen=page.waitForResponse(response=>response.url().endsWith('/task-directory')&&response.request().postDataJSON()?.open==='project');
  await directories.getByRole('menuitem',{name:'打开项目目录',exact:true}).click();
  assert.equal((await projectOpen).ok(),true);
  await directories.waitFor({state:'hidden'});
  await assertOpened(openedDirectory,project);
  await task.press('Shift+F10');
  const workspaceOpen=page.waitForResponse(response=>response.url().endsWith('/task-directory')&&response.request().postDataJSON()?.open==='workspace');
  await directories.getByRole('menuitem',{name:'打开任务工作副本',exact:true}).click();
  const workspaceResponse=await workspaceOpen;
  assert.equal(workspaceResponse.ok(),true);
  const workspace=path.join(state,'native-runs/task-1/checkout');
  assert.equal((await workspaceResponse.json()).workspace,workspace);
  await directories.waitFor({state:'hidden'});
  await assertOpened(openedDirectory,workspace);
  await page.getByRole('button',{name:'运行任务',exact:true}).click();
  try {
    await page.getByRole('button',{name:'查看待确认方案',exact:true}).click({timeout:10000});
  } catch (error) {
    const run=path.join(state,'native-runs/task-1');
    const saved=JSON.parse(await readFile(path.join(run,'workflow.json'),'utf8'));
    const turns=await Promise.all((await readdir(path.join(run,'turns'))).map(async turn=>{
      const prompt=await readFile(path.join(run,'turns',turn,'prompt.md'),'utf8').catch(()=>'');
      const [input]=prompt.split('本轮输入：').slice(1);
      if(!input)return null;
      const {stage,report_error}=JSON.parse(input.split('\n')[0]);
      return {stage,report_error};
    }));
    throw new Error(JSON.stringify({error:saved.last_error,turns}),{cause:error});
  }
  const approval=page.locator('.plan-approval');
  await approval.getByText('已核对项目结构，source.js 为现有界面入口',{exact:true}).waitFor();
  await approval.getByText('补充首页的品牌配色',{exact:true}).waitFor();
  await page.getByRole('button',{name:'确认方案并继续',exact:true}).click();
  await page.getByRole('button',{name:'查看待签收模块',exact:true}).click();
  await page.getByLabel('图纸或说明',{exact:true}).selectOption('design/demo/home/方案B/线框/demo-home-v1.svg');
  const drawing=page.getByRole('img',{name:'design/demo/home/方案B/线框/demo-home-v1.svg'});
  await drawing.waitFor();
  await drawing.evaluate(image=>image.decode());
  await assert.rejects(readFile(path.join(project,'design','方案对比.md')),{code:'ENOENT'});
  await page.getByLabel('选择设计方案',{exact:true}).selectOption('方案B');
  await page.getByRole('button',{name:'确认设计方案并继续',exact:true}).click();
  await assert.rejects(readFile(path.join(project,'design','设计规范.md')),{code:'ENOENT'});
  const finalSignoff=page.getByRole('button',{name:'签收图纸并交付',exact:true});
  await finalSignoff.waitFor();
  const run=path.join(state,'native-runs/task-1/workflow.json');
  const ready=JSON.parse(await readFile(run,'utf8'));
  assert.equal(ready.pending.task_id,'FINAL');
  assert.match(await readFile(path.join(project,'design','方案对比.md'),'utf8'), /备选方案/);
  await assert.rejects(readFile(path.join(project,'design','设计规范.md')),{code:'ENOENT'});
  await finalSignoff.click();
  await page.locator('.task-button[data-task-state="Succeeded"]').waitFor();
  assert.equal(await readFile(path.join(project,'source.js'),'utf8'),'original\n');
  assert.match(await readFile(path.join(project,'design','demo','home','方案B','视觉','demo-home-v1.svg'),'utf8'), /^<svg/);
  const workflow=JSON.parse(await readFile(run,'utf8'));
  assert.equal(workflow.calls,10);
  const headers={Origin:url};
  const progress=await page.request.post(`${url}/api/tasks/task-1/business-progress`,{headers,data:{}});
  const assignments=(await progress.json()).assignments;
  const signedCommits=new Map();
  for (const assignment of assignments) {
    const response=await page.request.post(`${url}/api/tasks/task-1/git-record`,{
      headers,data:{delivery_id:assignment.delivery_id}
    });
    assert.equal(response.ok(),true,await response.text());
    const result=await response.json();
    assert.equal(result.audit.status,'verified');
    if (!gitRepo) assert.equal(result.delivery.written_to_directory,['OPTIONS','FINAL'].includes(assignment.id));
    if (['OPTIONS','FINAL'].includes(assignment.id)) {
      signedCommits.set(assignment.id,result.commit);
      assert.equal(result.audit.content.reviewer.action,'accept');
    } else {
      assert.equal(result.audit.content.reviewer,null);
      assert.equal(result.audit.content.automatic_check.tree,result.tree);
      assert.equal(result.audit.content.automatic_check.passed,true);
    }
  }
  const response=await page.request.post(`${url}/api/service/project-history`,{headers:{Origin:url},data:{path:project}});
  const history=await response.json();
  if(gitRepo){assert.match(git('show','main:design/设计规范.md'),/方案 B/);}
  else{
    await assert.rejects(readFile(path.join(project,'.git')),{code:'ENOENT'});
    assert.deepEqual(new Set(history.versions.map(version=>version.commit)),new Set(signedCommits.values()));
    const finalCommit=signedCommits.get('FINAL');
    assert.ok(finalCommit);
    const restored=await page.request.post(`${url}/api/service/project-history`,{headers:{Origin:url},data:{path:project,action:'restore',commit:finalCommit}});
    assert.equal(restored.ok(),true,await restored.text());
    assert.equal(await readFile(path.join((await restored.json()).workspace,'source.js'),'utf8'),'original\n');
    const next=await page.request.post(`${url}/api/tasks`,{headers:{Origin:url},data:{
      name:'下一轮界面设计',agent:{...workflow.config,cwd:project,requirement:'补充下一轮设计'}
    }});
    assert.equal(next.ok(),true,await next.text());
    const copy=path.join(state,'native-runs/task-2/checkout');
    assert.equal(execFileSync(hostGit,['-C',copy,'rev-parse','HEAD'],{encoding:'utf8'}).trim(),finalCommit);
  }
});
