import {openExecutionView} from './form-options.mjs';
import test from 'node:test';import assert from 'node:assert/strict';
import {spawn} from 'node:child_process';import {createInterface} from 'node:readline';import {mkdtemp,mkdir,writeFile,rm} from 'node:fs/promises';import {tmpdir} from 'node:os';import path from 'node:path';
const {chromium}=await import(process.env.PLAYWRIGHT_MODULE||'playwright');
for(const width of [1100,390])test(`execution menu views follow new output and preserve manual reading at ${width}px`,{timeout:60000},async(t)=>{
 const root=await mkdtemp(path.join(tmpdir(),'execution-log-tabs-')),project=path.join(root,'project'),data=path.join(root,'data');await mkdir(project);
 const script=path.join(project,'stream.cjs');await writeFile(script,`const fs=require('node:fs');let current=0;function batch(label,count){for(let n=0;n<count;n++){console.log(JSON.stringify({action:'submit',summary:label+'结论 '+n}));console.log(label+'过程 '+n);}}batch('初始',40);setInterval(()=>{for(let n=1;n<=3;n++)if(current<n&&fs.existsSync('batch'+n)){current=n;batch('追加'+n,5);}if(fs.existsSync('finish'))process.exit(0);},80);`);
 const server=spawn(process.env.AUTO_MONITOR_WEB_BIN||path.resolve('target/debug/auto-monitor-web'),['--bind','127.0.0.1:0','--data-dir',data],{stdio:['ignore','pipe','pipe']});let stderr='';server.stderr.on('data',v=>stderr+=v);t.after(async()=>{if(server.exitCode===null){const end=new Promise(resolve=>server.once('exit',resolve));server.kill();await end;}await rm(root,{recursive:true,force:true});});
 const url=await new Promise((resolve,reject)=>{const timer=setTimeout(()=>reject(Error(stderr)),15000);server.on('error',reject);createInterface({input:server.stdout}).on('line',line=>{if(line.startsWith('Listening on ')){clearTimeout(timer);resolve(line.slice(13));}});});
 const response=await fetch(url+'/api/tasks',{method:'POST',headers:{'content-type':'application/json',origin:url},body:JSON.stringify({name:'实时日志',modules:[{name:'输出',program:process.execPath,args:[script],cwd:project}]})});assert.equal(response.status,201,await response.text());
 const browser=await chromium.launch({executablePath:process.env.CHROME_BIN||'/usr/bin/google-chrome',headless:true,args:['--no-sandbox']});t.after(()=>browser.close());const page=await browser.newPage({viewport:{width,height:900}}),errors=[];page.on('pageerror',e=>errors.push(String(e)));await page.goto(url);await page.getByRole('button',{name:'运行任务',exact:true}).click();
 const trigger=page.getByRole('tab',{name:'执行',exact:true});
 const menu=page.getByRole('menu',{name:'执行记录',exact:true});
 assert.equal(await menu.isVisible(),false);
 await trigger.click();
 await menu.waitFor();
 assert.deepEqual(await menu.getByRole('menuitemradio').allTextContents(),['执行结论','执行过程','原始日志与审查']);
 await menu.getByRole('menuitemradio',{name:'执行结论',checked:true}).waitFor();
 await trigger.click();
 await menu.waitFor({state:'hidden'});
 const fillsWorkspace = selector => page.waitForFunction(selector => {
  const output = document.querySelector(selector);
  const workspace = document.querySelector('.workspace-content');
  if (!output || !workspace) return false;
  const area = output.getBoundingClientRect();
  const bounds = workspace.getBoundingClientRect();
  return area.height > 100 && bounds.bottom - area.bottom >= -1 && bounds.bottom - area.bottom < 3;
 }, selector);
 const bottom=async selector=>{await page.waitForFunction(selector=>{const n=document.querySelector(selector);return n&&n.scrollHeight-n.scrollTop-n.clientHeight<3;},selector);};
 const conclusions=page.locator('.execution-conclusions');await conclusions.locator('summary').filter({hasText:/^初始结论 39$/}).waitFor();await bottom('.execution-conclusions');await fillsWorkspace('.execution-conclusions');
 const assertFullDate=async locator=>{
  const timestamp=await locator.locator('time').last().evaluate(time=>({
   value:time.textContent,
   expected:new Date(time.dateTime).toLocaleString(document.documentElement.lang,{
    year:'numeric',month:'2-digit',day:'2-digit',hour:'2-digit',minute:'2-digit',second:'2-digit',hourCycle:'h23',
   }),
  }));
  assert.equal(timestamp.value,timestamp.expected);
 };
 await assertFullDate(conclusions);
 const follow=label=>page.getByRole('button',{name:label+'：跟随最新',exact:true});
 await conclusions.evaluate(node=>node.scrollTop=0);await page.waitForFunction(()=>document.querySelector('.execution-log-actions button:not([hidden])').getAttribute('aria-pressed')==='false');await writeFile(path.join(project,'batch1'),'go');await conclusions.locator('summary').filter({hasText:/^追加1结论 4$/}).waitFor({state:'attached'});assert.ok(await conclusions.evaluate(node=>node.scrollTop)<3);await follow('执行结论').click();await bottom('.execution-conclusions');
 await openExecutionView(page,'执行过程');const events=page.getByRole('list',{name:'任务动态',exact:true});await events.locator('summary').filter({hasText:/^追加1过程 4$/}).waitFor();await bottom('.execution-events');await fillsWorkspace('.execution-events');assert.equal(await conclusions.isVisible(),false);
 await assertFullDate(events);
 await events.evaluate(node=>node.scrollTop=0);await page.waitForFunction(()=>document.querySelector('.execution-log-actions button:not([hidden])').getAttribute('aria-pressed')==='false');await writeFile(path.join(project,'batch2'),'go');await events.locator('summary').filter({hasText:/^追加2过程 4$/}).waitFor({state:'attached'});assert.ok(await events.evaluate(node=>node.scrollTop)<3);await follow('执行过程').click();await bottom('.execution-events');
 await openExecutionView(page,'原始日志与审查');const stdout=page.locator('.stdout');await stdout.getByText(/追加2过程 4/).waitFor();await bottom('.execution-raw-body');await fillsWorkspace('.execution-raw-body');assert.equal(await events.isVisible(),false);
 const raw=page.locator('.execution-raw-body');await raw.evaluate(node=>node.scrollTop=0);await page.waitForFunction(()=>document.querySelector('.execution-log-actions button:not([hidden])').getAttribute('aria-pressed')==='false');await writeFile(path.join(project,'batch3'),'go');await stdout.getByText(/追加3过程 4/).waitFor();assert.ok(await raw.evaluate(node=>node.scrollTop)<3);await follow('原始日志与审查').click();await bottom('.execution-raw-body');const legacyFollow=page.getByRole('checkbox',{name:'跟随输出',exact:true});assert.equal(await legacyFollow.isChecked(),true);await follow('原始日志与审查').click();assert.equal(await legacyFollow.isChecked(),false);await follow('原始日志与审查').click();await bottom('.execution-raw-body');
 await openExecutionView(page,'执行过程');await bottom('.execution-events');await openExecutionView(page,'执行结论');await bottom('.execution-conclusions');await trigger.focus();
 await page.keyboard.press('ArrowDown');
 await menu.waitFor();
 await page.waitForFunction(()=>document.activeElement?.textContent==='执行结论');
 await page.keyboard.press('End');
 await page.keyboard.press('Enter');
 await menu.waitFor({state:'hidden'});
 await page.getByRole('region',{name:'原始日志与审查',exact:true}).waitFor();
 await page.getByRole('tab',{name:'任务配置',exact:true}).click();assert.equal(await menu.isVisible(),false);
 await trigger.click();
 await menu.getByRole('menuitemradio',{name:'原始日志与审查',checked:true}).waitFor();
 await page.keyboard.press('Escape');
 await menu.waitFor({state:'hidden'});
 assert.equal(await trigger.evaluate(node=>node===document.activeElement),true);assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),true);assert.deepEqual(errors,[]);await writeFile(path.join(project,'finish'),'go');
 if(process.env.AUTO_MONITOR_UI_SCREENSHOTS){
  await mkdir(process.env.AUTO_MONITOR_UI_SCREENSHOTS,{recursive:true});
  await trigger.click();
  await menu.waitFor();
  await page.screenshot({path:path.join(process.env.AUTO_MONITOR_UI_SCREENSHOTS,`execution-menu-${width}.png`)});
 }
});
