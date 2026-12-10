import test from 'node:test';import assert from 'node:assert/strict';
import {spawn,execFileSync} from 'node:child_process';import {createInterface} from 'node:readline';
import {mkdtemp,mkdir,writeFile,readFile,rm,chmod} from 'node:fs/promises';import {tmpdir} from 'node:os';import path from 'node:path';
const {chromium}=await import(process.env.PLAYWRIGHT_MODULE||'playwright');
for(const width of [1100,390])test(`role paths resolve automatically and preserve manual values at ${width}px`,{timeout:90000},async(t)=>{
 const root=await mkdtemp(path.join(tmpdir(),'native-role-path-')),data=path.join(root,'data');await mkdir(data);const project=path.join(root,'project');await mkdir(project);const git=(...args)=>execFileSync('git',['-C',project,...args],{encoding:'utf8'});git('init','-b','main');git('config','user.name','自动识别测试');git('config','user.email','test@localhost');await writeFile(path.join(project,'README.md'),'initial');git('add','.');git('commit','-m','初始化自动识别测试');
 const codex=path.join(root,'codex.cjs'),claude=path.join(root,'claude.cjs'),gemini=path.join(root,'gemini.cjs');
 const catalogCalls=path.join(root,'catalog-calls');
 const fixture=`#!${process.execPath}
const fs=require('node:fs');
if(process.argv[2]!=='app-server'){fs.writeFileSync(${JSON.stringify(path.join(root,'unexpected-execution'))},'must not start');process.exit(9);}
fs.appendFileSync(${JSON.stringify(catalogCalls)},'catalog\\n');
require('node:readline').createInterface({input:process.stdin}).on('line',line=>{
 const request=JSON.parse(line);let result;
 if(request.method==='initialize')result={userAgent:'controlled-codex'};
 else if(request.method==='initialized')return;
 else if(request.method==='model/list')result=request.params.cursor?{data:[{id:'desktop-last',displayName:'第二页模型'}],nextCursor:null}:{data:[{id:'desktop-first',displayName:'第一页模型'}],nextCursor:'second-page'};
 else{fs.writeFileSync(${JSON.stringify(path.join(root,'unexpected-execution'))},request.method);process.exit(9);}
 process.stdout.write(JSON.stringify({id:request.id,result})+'\\n');
});
`;
 for(const file of [codex,claude]){await writeFile(file,fixture);await chmod(file,0o755);}
 const ids=['codex','claude','grok','gemini','cursor','antigravity','copilot','kimi','hermes','codebuddy','glm','deepseek','paseo'];
 const config={agents:Object.fromEntries(ids.map(id=>[id,{executable:path.join(root,'missing-'+id)}]))};config.agents.codex.executable=codex;config.agents.claude.executable=claude;config.agents.gemini.executable=gemini;
 const settings=path.join(data,'agent-settings.json');await writeFile(settings,JSON.stringify(config));
 const server=spawn(process.env.AUTO_MONITOR_WEB_BIN||'target/debug/auto-monitor-web',['--bind','127.0.0.1:0','--data-dir',data],{stdio:['ignore','pipe','pipe']});let stderr='';server.stderr.on('data',v=>stderr+=v);t.after(async()=>{if(server.exitCode===null){const ended=new Promise(resolve=>server.once('exit',resolve));server.kill();await ended;}await rm(root,{recursive:true,force:true});});
 const url=await new Promise((resolve,reject)=>{const timer=setTimeout(()=>reject(Error(stderr)),15000);createInterface({input:server.stdout}).on('line',line=>{if(line.startsWith('Listening on ')){clearTimeout(timer);resolve(line.slice(13));}});server.on('error',reject);});
 const browser=await chromium.launch({executablePath:process.env.CHROME_BIN||'/usr/bin/google-chrome',headless:true,args:['--no-sandbox']});t.after(()=>browser.close());const page=await browser.newPage({viewport:{width,height:900}}),errors=[];page.on('pageerror',error=>errors.push(String(error)));
 await page.goto(url);await page.getByRole('button',{name:'新建任务',exact:true}).click();const form=page.locator('#create-form');await form.locator('[name="task-kind"]').selectOption('agent');
 const ready=async(expected)=>{try{await page.waitForFunction(expected=>['worker','reviewer','referee'].every(role=>document.querySelector(`#create-form [name="${role}-program"]`).value===expected),expected);}catch(error){throw Error(String(error)+' '+JSON.stringify(await form.evaluate(form=>Object.fromEntries(['worker','reviewer','referee'].map(role=>[role,Object.fromEntries(['provider','program','model'].map(key=>[key,form.elements.namedItem(role+'-'+key).value]))])))));}};
 await ready(codex);assert.equal(await form.locator('[name="worker-program"]').isVisible(),false);assert.equal(await form.locator('[name="referee-provider"]').isVisible(),false);assert.equal(await form.locator('[name="max-calls"]').isVisible(),false);
 await page.waitForFunction(()=>['worker','reviewer','referee'].every(role=>{
  const input=document.querySelector('#create-form [name="'+role+'-model"]');
  return [...document.getElementById(input.getAttribute('list')).options].some(option=>option.value==='desktop-last');
 }));
 for(const role of ['worker','reviewer','referee']){
  const options=await form.locator('[name="'+role+'-model"]').evaluate(input=>[...document.getElementById(input.getAttribute('list')).options].map(option=>option.value));
  assert.ok(options.includes('desktop-first'));assert.ok(options.includes('desktop-last'));
 }
 await form.locator('[name="name"]').fill('自动识别后直接创建');await form.locator('[name="requirement"]').fill('沿默认执行器交付需求');await form.locator('[name="project-cwd"]').fill(project);
 if(process.env.AUTO_MONITOR_UI_SCREENSHOTS){await mkdir(process.env.AUTO_MONITOR_UI_SCREENSHOTS,{recursive:true});await form.locator('#role-fields').scrollIntoViewIfNeeded();await page.screenshot({path:path.join(process.env.AUTO_MONITOR_UI_SCREENSHOTS,`task-config-${width}.png`)});}
 await form.getByRole('button',{name:'创建',exact:true}).click();await page.getByRole('button',{name:'自动识别后直接创建',exact:true}).waitFor();const stored=JSON.parse(await readFile(path.join(data,'native-runs/task-1/workflow.json'),'utf8'));assert.equal(stored.config.worker.program,codex);assert.equal(stored.config.reviewer.program,codex);assert.equal(stored.config.max_agent_calls,1000);assert.equal(stored.config.max_runtime_seconds,36000);
 await page.getByRole('button',{name:'新建任务',exact:true}).click();await form.locator('[name="task-kind"]').selectOption('agent');await ready(codex);await form.locator('.role-options > summary').click();for(const role of ['worker','reviewer','referee'])await form.locator(`[name="${role}-model"]`).fill('gpt-6.1-sol');
 await form.locator('[name="worker-provider"]').selectOption('claude');assert.equal(await form.locator('[name="worker-program"]').inputValue(),claude);assert.equal(await form.locator('[name="worker-model"]').inputValue(),'gpt-6.1-sol');
 const manual=path.join(root,'manual-tool');await form.locator('[name="worker-program"]').fill(manual);await form.getByRole('button',{name:'自动识别执行器',exact:true}).click();await page.waitForFunction(()=>!document.querySelector('#create-form .role-discovery-actions button').disabled);assert.equal(await form.locator('[name="worker-program"]').inputValue(),manual);
 let release,started;const held=new Promise(resolve=>release=resolve),reached=new Promise(resolve=>started=resolve);await page.route('**/api/service/agents-discover',async route=>{const response=await route.fetch();started();await held;await route.fulfill({response});});
 await form.getByRole('button',{name:'自动识别执行器',exact:true}).click();await reached;const newer=path.join(root,'edited-while-detecting');await form.locator('[name="worker-program"]').fill(newer);release();await page.unrouteAll({behavior:'wait'});await page.waitForFunction(()=>!document.querySelector('#create-form .role-discovery-actions button').disabled);assert.equal(await form.locator('[name="worker-program"]').inputValue(),newer);

 await form.locator('[name="worker-program"]').fill('');await form.locator('[name="worker-provider"]').selectOption('gemini');await page.waitForFunction(()=>document.querySelector('#create-form [data-role-discovery="worker"]').textContent.includes('未发现 gemini'));
 await writeFile(gemini,fixture);await chmod(gemini,0o755);await form.getByRole('button',{name:'自动识别执行器',exact:true}).click();await page.waitForFunction(expected=>document.querySelector('#create-form [name="worker-program"]').value===expected,gemini);assert.equal(await form.locator('[name="worker-program"]').evaluate(node=>node.validationMessage),'');
 await form.locator('[name="worker-provider"]').selectOption('mcp');assert.equal(await form.locator('[name="worker-program"]').isVisible(),false);assert.equal(await form.locator('[name="worker-program"]').evaluate(node=>node.required),false);
 await form.getByRole('button',{name:'取消',exact:true}).click();config.agents.codex.executable=path.join(root,'no-codex');await writeFile(settings,JSON.stringify(config));await page.getByRole('button',{name:'新建任务',exact:true}).click();await form.locator('[name="task-kind"]').selectOption('agent');await ready(claude);for(const role of ['worker','reviewer','referee'])assert.equal(await form.locator(`[name="${role}-provider"]`).inputValue(),'claude');
 const callsBefore=await readFile(catalogCalls,'utf8');
 const detected=await fetch(url+'/api/service/agents-discover',{method:'POST',headers:{'content-type':'application/json',origin:new URL(url).origin},body:'{}'}).then(r=>r.json());assert.equal(detected.processes_started,0);assert.equal(detected.model_calls,0);assert.equal(await readFile(catalogCalls,'utf8'),callsBefore);
 await assert.rejects(readFile(path.join(root,'unexpected-execution')),{code:'ENOENT'});assert.deepEqual(errors,[]);assert.equal(await form.evaluate(node=>node.scrollWidth<=node.clientWidth),true);assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),true);
});
