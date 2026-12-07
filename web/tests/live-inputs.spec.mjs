import {selectContentCheck} from "./form-options.mjs";
import {openWorkspaceSection} from "./form-options.mjs";
import {openAdvancedTaskOptions} from "./form-options.mjs";
// Real Chrome, local roles, HTTP and Git; no model calls.
import test from 'node:test';import assert from 'node:assert/strict';
import {spawn,execFileSync} from 'node:child_process';import {createInterface} from 'node:readline';
import {mkdtemp,mkdir,writeFile,readFile,readdir,rm,chmod} from 'node:fs/promises';import {tmpdir} from 'node:os';import path from 'node:path';
const {chromium}=await import(process.env.PLAYWRIGHT_MODULE||'playwright');
async function waitFile(file,predicate=()=>true){const until=Date.now()+15000;while(Date.now()<until){try{const value=JSON.parse(await readFile(file,'utf8'));if(predicate(value))return value;}catch(e){if(e.code!=='ENOENT')throw e;}await new Promise(r=>setTimeout(r,50));}throw new Error(`未观察到预期状态：${file} ${await readFile(file,'utf8')}`);}
for(const width of [1100,390])test(`running requirements save, refresh, pause and resume at ${width}px`,{timeout:90000},async(t)=>{
 const root=await mkdtemp(path.join(tmpdir(),'native-live-input-')),project=path.join(root,'project'),state=path.join(root,'state');await mkdir(project);
 const git=(...args)=>execFileSync('git',['-C',project,...args],{encoding:'utf8'});git('init','-b','main');git('config','user.name','追加需求验收');git('config','user.email','test@localhost');await writeFile(path.join(project,'README.md'),'initial');git('add','.');git('commit','-m','初始化追加需求验收项目');
 const adapter=path.join(root,'role.cjs');await writeFile(adapter,`#!${process.execPath}
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict'),args=process.argv.slice(2),text=fs.readFileSync(0,'utf8');
const context=JSON.parse(text.slice(text.indexOf('本轮输入：')+'本轮输入：'.length).split(String.fromCharCode(10))[0]),result=context.report_template;
const contract=(id,verify)=>({id,module_id:'main',file:'app.txt',symbol:'deliver',objective:'验证交付内容',inputs:'当前需求',outputs:'已验证的 app.txt',boundaries:['仅 app.txt'],verification:['Given 已有交付 | When 读取 | Then app.txt 是 delivered'],depends_on:[],delivery_scope:verify?'requirement':'function',criterion_ids:verify?['main:1','req:1:1']:['main:1'],check_ids:['check:1'],test_files:[],edit_files:verify?[]:['app.txt'],dispatch_requirements:verify?null:{workspace:'project_worktree',tests:[]},publication_check_ids:[],review_test:null,...(verify?{kind:'verification',publication_source_task:null}:{})});
if(context.stage==='plan'){
 if(context.requirement.includes('运行中补充甲')){
  assert.ok(context.attachments.some(a=>a.text.includes('附件中的补充要求')));
  result.retired_task_ids=context.remaining_assignments.map(task=>task.id);result.plan=[contract('VERIFY-'+context.accepted.length,true)];
 }else{const verify=contract('VERIFY',true);verify.depends_on=['BUILD'];result.plan=[contract('BUILD',false),verify];}
}
if(context.stage==='coverage')result.action='accept';
if(context.stage==='execute'){
 if(context.task.id==='BUILD'){
  fs.writeFileSync(path.join(context.workspace,'app.txt'),'delivered');
  fs.writeFileSync(path.join(context.execution_root,'ready.json'),JSON.stringify({ready:true}));
  const until=Date.now()+45000;while(!fs.existsSync(path.join(context.execution_root,'release'))){assert.ok(Date.now()<until,'等待测试释放超时');Atomics.wait(new Int32Array(new SharedArrayBuffer(4)),0,0,20);}
 }
 assert.equal(fs.readFileSync(path.join(context.workspace,'app.txt'),'utf8'),'delivered');
 const log=path.join(context.execution_root,'actual.log');fs.writeFileSync(log,'content assertion passed');result.execution_results=[{check_id:'check:1',command:context.checks['check:1'],status:'passed',exit_code:0,stdout:log,stderr:'',artifacts:[log]}];result.evidence=[log];
}
if(context.stage==='review')assert.equal(fs.readFileSync(path.join(context.workspace,'app.txt'),'utf8'),'delivered');
fs.writeFileSync(args[args.indexOf('-o')+1],JSON.stringify(result));
`);await chmod(adapter,0o755);
 const server=spawn(process.env.AUTO_MONITOR_WEB_BIN||path.resolve('target/debug/auto-monitor-web'),['--bind','127.0.0.1:0','--data-dir',state],{stdio:['ignore','pipe','pipe']});let errors='';server.stderr.on('data',b=>errors+=b);t.after(async()=>{if(server.exitCode===null){const end=new Promise(r=>server.once('exit',r));server.kill();await end;}if(process.env.AUTO_MONITOR_DEBUG_KEEP){console.log('debug artifacts: '+root);}else await rm(root,{recursive:true,force:true});});
 const url=await new Promise((resolve,reject)=>{const timer=setTimeout(()=>reject(new Error(errors)),15000);createInterface({input:server.stdout}).on('line',line=>{if(line.startsWith('Listening on ')){clearTimeout(timer);resolve(line.slice(13));}});server.on('error',reject);});
 const browser=await chromium.launch({executablePath:process.env.CHROME_BIN||'/usr/bin/google-chrome',headless:true,args:['--no-sandbox']});t.after(()=>browser.close());const page=await browser.newPage({viewport:{width,height:900}}),pageErrors=[];page.on('pageerror',e=>pageErrors.push(String(e)));
 await page.goto(url);await page.getByRole('button',{name:'新建任务',exact:true}).click();const create=page.locator('#create-dialog');await create.locator('[name="task-kind"]').selectOption('agent');await openAdvancedTaskOptions(page);await create.getByLabel('任务名称',{exact:true}).fill('运行中追加需求');await create.getByLabel('需求',{exact:true}).fill('交付 app.txt 内容 delivered');await create.getByLabel('项目绝对路径',{exact:true}).fill(project);for(const role of ['worker','reviewer'])await create.locator(`[name="${role}-program"]`).fill(adapter);await create.getByLabel('每项验收后合回原分支',{exact:true}).check();await selectContentCheck(page,project);await create.getByRole('button',{name:'创建',exact:true}).click();await create.waitFor({state:'hidden'});await page.getByRole('button',{name:'运行任务',exact:true}).click();
 const run=path.join(state,'native-runs/task-1'),workflowFile=path.join(run,'workflow.json');const before=await waitFile(workflowFile,r=>r.calls===3);const context=await waitFile(path.join(run,'turns/000003/context.json'));await waitFile(path.join(context.execution_root,'ready.json'));
 const directions=page.getByRole('form',{name:'更新任务需求',exact:true}),input=directions.getByLabel('补充或调整的需求',{exact:true}),mode=directions.getByLabel('需求处理方式',{exact:true});
 await directions.waitFor();const composerBox=await page.locator('.workspace-composer').boundingBox();assert.ok(composerBox.y>=0&&composerBox.y+composerBox.height<=901);
 await input.fill('未提交的中文调整');await page.getByRole('tab',{name:'需求',exact:true}).click();await page.getByLabel('当前完整需求',{exact:true}).getByText('交付 app.txt 内容 delivered',{exact:true}).waitFor();assert.equal(await input.inputValue(),'未提交的中文调整');
 await page.getByRole('tab',{name:'执行',exact:true}).click();assert.equal(await input.inputValue(),'未提交的中文调整');
 assert.equal(await directions.getByRole('button',{name:'追加需求',exact:true}).isEnabled(),true);await openWorkspaceSection(page,'运行与资源');assert.equal(await page.getByRole('button',{name:'更新运行上限',exact:true}).isDisabled(),true);await page.getByRole('tab',{name:'执行',exact:true}).click();
 await input.fill('运行中补充甲：核对已交付内容');await page.route('**/api/tasks/task-1/directions',route=>route.fulfill({status:503,body:'测试服务暂时不可用'}),{times:1});await directions.getByRole('button',{name:'追加需求',exact:true}).click();await directions.getByRole('alert').waitFor();assert.equal(await input.inputValue(),'运行中补充甲：核对已交付内容');await directions.getByLabel('图片或文档',{exact:true}).setInputFiles({name:'补充.txt',mimeType:'text/plain',buffer:Buffer.from('附件中的补充要求')});await directions.getByRole('button',{name:'追加需求',exact:true}).click();await directions.getByRole('status').filter({hasText:'需求已保存，当前角色结束后交给 Reviewer 拆解。'}).waitFor();
 assert.equal(await directions.getByLabel('补充或调整的需求',{exact:true}).inputValue(),'');let active=JSON.parse(await readFile(workflowFile,'utf8'));assert.deepEqual(active.binding,before.binding);assert.equal(active.calls,3);assert.equal((await fetch(url+'/api/tasks').then(r=>r.json()))[0].status,'Running');
 await page.reload();await page.getByRole('tab',{name:'需求',exact:true}).click();await page.getByRole('list',{name:'待处理追加需求',exact:true}).getByText('运行中补充甲：核对已交付内容',{exact:true}).waitFor();
 await mode.selectOption('queue');await input.fill('后续核对丙');await directions.getByRole('button',{name:'加入后续队列',exact:true}).click();await directions.getByRole('status').filter({hasText:'已保存'}).waitFor();assert.equal(await mode.inputValue(),'queue');await mode.selectOption('directions');
 await directions.getByLabel('补充或调整的需求',{exact:true}).fill('运行中补充乙：保留现有成果');await directions.getByLabel('保存后暂停',{exact:true}).check();await input.press('Control+Enter');await directions.getByRole('status').filter({hasText:'正在暂停'}).waitFor();
 if(process.env.AUTO_MONITOR_UI_SCREENSHOTS){await mkdir(process.env.AUTO_MONITOR_UI_SCREENSHOTS,{recursive:true});await directions.scrollIntoViewIfNeeded();await page.screenshot({path:path.join(process.env.AUTO_MONITOR_UI_SCREENSHOTS,`live-inputs-saved-${width}.png`)});}
 await writeFile(path.join(context.execution_root,'release'),'continue');await waitFile(path.join(state,'native-tasks/task-1.json'),r=>r.task.status==='Paused');await page.reload();await page.getByRole('button',{name:'恢复任务',exact:true}).click();await waitFile(path.join(state,'native-tasks/task-1.json'),r=>r.task.status==='Succeeded');
 const complete=JSON.parse(await readFile(workflowFile,'utf8'));assert.equal(complete.last_input_id,3);assert.equal(complete.config.requirement.split('运行中补充甲').length-1,1);assert.ok(complete.config.requirement.includes('运行中补充乙'));assert.ok(complete.config.requirement.includes('后续核对丙'));assert.equal(complete.requirement_queue.length,0);assert.equal(await readFile(path.join(project,'app.txt'),'utf8'),'delivered');assert.equal(git('status','--porcelain'),'');assert.notDeepEqual(complete.binding,before.binding);
 await page.getByRole('tab',{name:'需求',exact:true}).click();await page.getByRole('button',{name:'刷新需求',exact:true}).click();await page.waitForFunction(()=>document.querySelector('.requirement-text')?.textContent.includes('后续核对丙'));const full=await page.getByLabel('当前完整需求',{exact:true}).textContent();assert.ok(full.includes('运行中补充甲')&&full.includes('运行中补充乙')&&full.includes('交付 app.txt'));const plans=(await Promise.all((await readdir(path.join(run,'turns'))).filter(name=>/^\d+$/.test(name)).map(name=>readFile(path.join(run,'turns',name,'context.json'),'utf8').then(JSON.parse)))).filter(row=>row.stage==='plan');assert.ok(plans.some(p=>p.requirement.includes('运行中补充甲')));assert.ok(plans.some(p=>p.requirement.includes('后续核对丙')));
 const firstReport=JSON.parse(await readFile(path.join(run,'turns/000003/report.json'),'utf8'));assert.equal(firstReport.action,'submit');assert.equal(firstReport.input_revision,before.binding.input_revision);assert.equal(complete.deliveries.filter(r=>r.kind==='candidate'&&r.task_id==='BUILD').length,1);
 assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),true);assert.deepEqual(pageErrors,[]);
});
