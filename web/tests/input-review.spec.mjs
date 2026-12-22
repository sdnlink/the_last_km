// Real Reviewer subprocess, readonly native isolation, durable queue and browser controls.
import test from 'node:test';import assert from 'node:assert/strict';
import {spawn,execFileSync} from 'node:child_process';import {createInterface} from 'node:readline';
import {mkdtemp,mkdir,writeFile,readFile,rm,chmod} from 'node:fs/promises';import {tmpdir} from 'node:os';import path from 'node:path';
const {chromium}=await import(process.env.PLAYWRIGHT_MODULE||'playwright');
for(const width of [1100,390])test(`Reviewer analyzes composer requirements before queueing at ${width}px`,{timeout:90000},async(t)=>{
 const root=await mkdtemp(path.join(tmpdir(),'reviewer-intake-')),project=path.join(root,'project'),data=path.join(root,'data');await mkdir(project);
 const git=(...args)=>execFileSync('git',['-C',project,...args],{encoding:'utf8'});git('init','-b','main');git('config','user.name','需求分析测试');git('config','user.email','test@localhost');await writeFile(path.join(project,'README.md'),'保留原始代码');git('add','.');git('commit','-m','初始化需求分析测试');
 const adapter=path.join(root,'reviewer.cjs');await writeFile(adapter,`#!${process.execPath}
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict'),args=process.argv.slice(2),text=fs.readFileSync(0,'utf8');
const context=JSON.parse(text.slice(text.indexOf('本轮输入：')+'本轮输入：'.length).split(String.fromCharCode(10))[0]),report=context.report_template;
assert.equal(context.read_only,true);assert.ok(context.input_analysis);assert.ok(context.input_analysis.current_requirements.includes('原始需求'));assert.throws(()=>fs.writeFileSync(path.join(context.workspace,'README.md'),'不得修改'));
if(context.input_analysis.original_text.includes('需要澄清')&&context.agent.model!=='repaired'){report.action='wait';report.summary='需要明确报表时间范围';report.wait_condition='请明确新增报表使用的时间范围';}
else{
 if(context.input_analysis.original_text.includes('月报')){
  assert.ok(context.attachments.some(a=>a.text?.includes('附件中的验收要求')));
  const image=args[args.indexOf('--image')+1];
  assert.ok(args.includes('--image')&&image.endsWith('.png'));
  assert.equal(fs.readFileSync(image).subarray(1,4).toString(),'PNG');
 }
 report.summary='增加可按月份筛选的报表，保留已有功能。';report.requests=['按月份筛选报表并展示汇总结果','验证空结果与原有功能均正常'];
}
setTimeout(()=>fs.writeFileSync(args[args.indexOf('-o')+1],JSON.stringify(report)),800);
`);await chmod(adapter,0o755);
 const server=spawn(process.env.AUTO_MONITOR_WEB_BIN||path.resolve('target/debug/auto-monitor-web'),['--bind','127.0.0.1:0','--data-dir',data],{stdio:['ignore','pipe','pipe']});let errors='';server.stderr.on('data',b=>errors+=b);t.after(async()=>{if(server.exitCode===null){const done=new Promise(r=>server.once('exit',r));server.kill();await done;}if(!process.env.AUTO_MONITOR_DEBUG_KEEP)await rm(root,{recursive:true,force:true});else console.log(root);});
 const url=await new Promise((resolve,reject)=>{const timer=setTimeout(()=>reject(Error(errors)),15000);createInterface({input:server.stdout}).on('line',line=>{if(line.startsWith('Listening on ')){clearTimeout(timer);resolve(line.slice(13));}});server.on('error',reject);});
 const api=async(action,payload)=>{const response=await fetch(url+action,payload?{method:'POST',headers:{'content-type':'application/json',origin:url},body:JSON.stringify(payload)}:{});if(!response.ok)throw Error(await response.text());return response.json();};
 const role={program:adapter,provider:'codex'};await api('/api/tasks',{name:'新增需求先分析',agent:{cwd:project,requirement:'原始需求：保留现有功能\n'+Array.from({length:120},(_,i)=>`原始验收条目 ${i+1}：保留已交付业务`).join('\n'),worker:role,reviewer:role,max_agent_calls:10}});
 const browser=await chromium.launch({executablePath:process.env.CHROME_BIN||'/usr/bin/google-chrome',headless:true,args:['--no-sandbox']});t.after(()=>browser.close());const page=await browser.newPage({viewport:{width,height:900}}),pageErrors=[];page.on('pageerror',e=>pageErrors.push(String(e)));if(process.env.AUTO_MONITOR_UI_SCREENSHOTS)await page.coverage.startJSCoverage({resetOnNavigation:false});await page.goto(url);
 await page.getByRole('button',{name:/新建任务/}).click();
 const create=page.locator('#create-dialog'),kind=create.getByLabel('开发任务类型',{exact:true}),newRequirement=create.getByLabel('需求',{exact:true});
 await newRequirement.fill('修复提交时崩溃');
 assert.equal(await kind.inputValue(),'bugfix');
 await newRequirement.fill('保持现有行为，提取重复逻辑');
 assert.equal(await kind.inputValue(),'refactor');
 await kind.selectOption('feature');
 await newRequirement.fill('修复提交时崩溃，补充描述');
 assert.equal(await kind.inputValue(),'feature');
 await create.getByLabel('交付类型',{exact:true}).selectOption('documentation');
 assert.equal(await kind.isVisible(),false);
 await create.getByRole('button',{name:'取消',exact:true}).click();
 const composer=page.getByRole('form',{name:'更新任务需求',exact:true}),input=composer.getByLabel('补充或调整的需求',{exact:true}),send=composer.getByRole('button',{name:'分析并加入队列',exact:true});
 assert.equal(await composer.locator('[name="input-mode"]').count(),0);
 await input.fill('新增月报，可以按月份筛选，不删除已有需求');
 const paste=async(name,type,base64)=>input.evaluate((node,{name,type,base64})=>{
  const clipboardData=new DataTransfer();
  clipboardData.items.add(new File([Uint8Array.from(atob(base64),char=>char.charCodeAt(0))],name,{type}));
  return node.dispatchEvent(new ClipboardEvent('paste',{clipboardData,bubbles:true,cancelable:true}));
 },{name,type,base64});
 const attachments=composer.getByRole('list',{name:'待发送附件',exact:true});
 assert.equal(await paste('已移除.txt','text/plain',Buffer.from('should not be uploaded').toString('base64')),false);
 await attachments.getByRole('button',{name:'移除附件 已移除.txt',exact:true}).click();
 assert.equal(await attachments.isVisible(),false);
 const png='iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVQIHWP4z8DwHwAFgAI/ScLttAAAAABJRU5ErkJggg==';
 assert.equal(await paste('image','image/png',png),false);
 assert.equal(await paste('移除.png','image/png',png),false);
 assert.equal(await paste('预览后移除.png','image/png',png),false);
 assert.equal(await paste('验收.txt','text/plain',Buffer.from('附件中的验收要求：支持空结果').toString('base64')),false);
 const names=attachments.locator('.composer-file-name');
 assert.deepEqual(await names.allTextContents(),['image.png','移除.png','预览后移除.png','验收.txt']);
 assert.ok(await attachments.evaluate(list=>list.parentElement.contains(list.closest('form').elements.namedItem('text'))));
 assert.equal(await composer.locator('.composer-controls img,.composer-controls .composer-file-name').count(),0);
 const preview=page.getByRole('dialog',{name:'图片预览',exact:true});
 const retained=attachments.getByRole('button',{name:'查看图片 image.png',exact:true});
 const remove=attachments.getByRole('button',{name:'移除附件 移除.png',exact:true});
 const removeFromPreview=attachments.getByRole('button',{name:'查看图片 预览后移除.png',exact:true});
 await page.waitForFunction(()=>document.querySelector('.composer-thumbnail img')?.naturalWidth>0);
 await retained.focus();
 await retained.press('Enter');
 await preview.getByRole('img',{name:'image.png',exact:true}).waitFor();
 await page.waitForFunction(()=>document.querySelector('.composer-preview[open] img')?.naturalWidth>0);
 await page.keyboard.press('Escape');
 assert.equal(await preview.isVisible(),false);
 assert.ok(await retained.evaluate(button=>document.activeElement===button));
 assert.ok(await remove.evaluate(button=>{
  const close=button.getBoundingClientRect(),thumbnail=button.previousElementSibling.getBoundingClientRect();
  return close.left>=thumbnail.left+thumbnail.width/2&&close.top>=thumbnail.top&&
    close.right<=thumbnail.right&&close.bottom<=thumbnail.top+thumbnail.height/2;
 }));
 await remove.click();
 assert.equal(await preview.isVisible(),false);
 assert.deepEqual(await names.allTextContents(),['image.png','预览后移除.png','验收.txt']);
 assert.ok(await removeFromPreview.evaluate(button=>document.activeElement===button));
 await removeFromPreview.click();
 await preview.getByRole('button',{name:'删除图片',exact:true}).click();
 assert.equal(await preview.isVisible(),false);
 assert.deepEqual(await names.allTextContents(),['image.png','验收.txt']);
 await composer.getByLabel('图片或文档',{exact:true}).setInputFiles({name:'补充.md',mimeType:'text/markdown',buffer:Buffer.from('文件选择也可继续使用')});
 assert.deepEqual(await names.allTextContents(),['image.png','验收.txt','补充.md']);
 assert.equal(await input.inputValue(),'新增月报，可以按月份筛选，不删除已有需求');
 const uploads=[];
 page.on('request',request=>{if(request.url().endsWith('/api/service/attachments-upload'))uploads.push(request.postDataJSON().name);});
 await page.route('**/api/tasks/task-1/review-input',route=>route.fulfill({status:503,body:'模拟网络中断'}),{times:1});await input.dispatchEvent('keydown',{key:'Enter',isComposing:true,bubbles:true});
 await input.dispatchEvent('keydown',{key:'Enter',keyCode:229,bubbles:true});
 await input.press('Shift+Enter');assert.ok((await input.inputValue()).includes('\n'));
 await input.fill('新增月报，可以按月份筛选，不删除已有需求');
 await input.press('Enter');await composer.getByRole('alert').waitFor();assert.ok((await input.inputValue()).includes('新增月报'));
 const before=(await api('/api/tasks'))[0];await input.press('Control+Enter');await composer.getByRole('status').filter({hasText:'Reviewer'}).waitFor();assert.equal(await input.inputValue(),'');assert.equal((await api('/api/tasks'))[0].status,'Pending');
 assert.equal(await attachments.isVisible(),false);
 assert.ok(uploads.includes('image.png')&&!uploads.includes('移除.png')&&!uploads.includes('预览后移除.png')&&!uploads.includes('已移除.txt'));
 await page.getByRole('tab',{name:'需求',exact:true}).click();await page.getByRole('heading',{name:'需求总览',exact:true}).waitFor();assert.equal(await page.locator('.requirement-source').isVisible(),false);await page.getByRole('navigation',{name:'需求页面',exact:true}).getByRole('button',{name:'需求分析记录',exact:true}).click();const analyses=page.getByRole('list',{name:'Reviewer 需求分析',exact:true});await analyses.getByRole('button',{name:'分析完成，已加入队列',exact:true}).waitFor();
 const queued=(await api('/api/tasks'))[0];assert.equal(queued.workflow.calls,0);assert.equal(queued.workflow.total_usage.calls,1);assert.equal(queued.workflow.requirement_queue.length,1);assert.ok(queued.workflow.requirement_queue[0].text.includes('新增月报'));assert.ok(queued.workflow.requirement_queue[0].text.includes('验证空结果'));assert.equal(queued.workflow.requirement_queue[0].review.original_text,'新增月报，可以按月份筛选，不删除已有需求');assert.equal(queued.workflow.phase,before.workflow.phase);
 await assert.rejects(api('/api/tasks/task-1/review-input',{
  id:queued.workflow.input_reviews[0].id,text:'新增月报，可以按月份筛选，不删除已有需求',attachments:[],
 }),/附件已变化/);
 assert.equal((await api('/api/tasks'))[0].workflow.total_usage.calls,1);
 assert.equal(await readFile(path.join(project,'README.md'),'utf8'),'保留原始代码');
 await input.fill('需要澄清：再增加一个报表');await send.click();await analyses.getByRole('button',{name:'分析未完成',exact:true}).click();await analyses.getByText('需要澄清：再增加一个报表',{exact:true}).waitFor();assert.equal(await page.getByRole('heading',{name:'需求总览',exact:true}).isVisible(),false);assert.equal(await analyses.locator('summary:visible').count(),0);if(process.env.AUTO_MONITOR_UI_SCREENSHOTS)await page.screenshot({path:path.join(process.env.AUTO_MONITOR_UI_SCREENSHOTS,`analysis-detail-${width}.png`)});assert.equal((await api('/api/tasks'))[0].workflow.requirement_queue.length,1);
 await page.reload();await page.getByRole('tab',{name:'需求',exact:true}).click();await page.getByRole('navigation',{name:'需求页面',exact:true}).getByRole('button',{name:'需求分析记录',exact:true}).click();await analyses.getByRole('button',{name:'分析未完成',exact:true}).click();await analyses.getByRole('button',{name:'重试分析',exact:true}).waitFor();
 await api('/api/tasks/task-1/roles',{reviewer:{...role,model:'repaired'}});await analyses.getByRole('button',{name:'重试分析',exact:true}).click();await page.waitForFunction(()=>[...document.querySelectorAll('.input-reviews>li>.requirement-review-link')].filter(n=>n.getAttribute('aria-label')==='分析完成，已加入队列').length===2);
 const done=(await api('/api/tasks'))[0];assert.equal(done.workflow.requirement_queue.length,2);assert.equal(done.workflow.total_usage.calls,3);assert.equal(done.workflow.calls,0);
 const id=done.workflow.input_reviews[0].id;await api('/api/tasks/task-1/retry-input-review',{id});await page.waitForFunction(()=>!document.querySelector('.input-reviews')?.textContent.includes('Reviewer 正在分析'));assert.equal((await api('/api/tasks'))[0].workflow.requirement_queue.length,2);
 await page.getByRole('button',{name:'返回分析记录',exact:true}).click();await page.getByRole('button',{name:'返回需求总览',exact:true}).click();await page.getByRole('heading',{name:'需求总览',exact:true}).waitFor();
 const overview=page.getByRole('region',{name:'需求总览',exact:true});
 assert.deepEqual(await overview.getByRole('definition').allTextContents(),['0','2','2']);
 assert.equal(await page.locator('.requirement-workspace summary:visible').count(),0);
 await overview.getByRole('button',{name:'补充需求',exact:true}).click();assert.equal(await input.evaluate(node=>document.activeElement===node),true);
 await page.getByRole('navigation',{name:'需求页面',exact:true}).getByRole('button',{name:'待处理与后续需求',exact:true}).click();
 const queuedOriginals=done.workflow.requirement_queue.map(row=>row.review.original_text);
 await page.getByRole('list',{name:'后续需求队列',exact:true}).getByRole('button',{name:'上移',exact:true}).click();
 await page.waitForFunction(async expected=>(await fetch('/api/tasks').then(r=>r.json()))[0].workflow.requirement_queue[0].review.original_text===expected,queuedOriginals[1]);
 await page.getByRole('list',{name:'后续需求队列',exact:true}).getByRole('button',{name:'下移',exact:true}).click();
 await page.waitForFunction(async expected=>(await fetch('/api/tasks').then(r=>r.json()))[0].workflow.requirement_queue[0].review.original_text===expected,queuedOriginals[0]);
 await api('/api/tasks/task-1/queue',{text:'直接补充的完整原文，仍可展开阅读，不触发 Reviewer 分析。'});
 await page.reload();await page.getByRole('tab',{name:'需求',exact:true}).click();await page.getByRole('navigation',{name:'需求页面',exact:true}).getByRole('button',{name:'待处理与后续需求',exact:true}).click();
 const plain=page.getByRole('list',{name:'后续需求队列',exact:true}).locator(':scope>li').last();
 await plain.getByText('排队 3',{exact:true}).waitFor();
 await plain.getByText('直接补充的完整原文，仍可展开阅读，不触发 Reviewer 分析。',{exact:true}).waitFor();
 await plain.getByRole('button',{name:'移除',exact:true}).click();
 await page.waitForFunction(async()=>(await fetch('/api/tasks').then(r=>r.json()))[0].workflow.requirement_queue.length===2);
 // Long real requirements and a resized composer share the available height;
 // the footer must never paint over the workspace, even in a short window.
 await page.getByRole('button',{name:'返回需求总览',exact:true}).click();await page.getByRole('navigation',{name:'需求页面',exact:true}).getByRole('button',{name:'开发方案与验收确认',exact:true}).focus();await page.keyboard.press('Enter');await page.getByRole('heading',{name:'开发方案与验收确认',exact:true}).waitFor();await page.getByText('当前任务通过补充需求确认业务决定，尚无待确认的执行方案。',{exact:true}).waitFor();await page.getByRole('button',{name:'返回需求总览',exact:true}).click();assert.equal(await page.getByRole('navigation',{name:'需求页面',exact:true}).getByRole('button',{name:'开发方案与验收确认',exact:true}).evaluate(node=>document.activeElement===node),true);await page.getByRole('button',{name:'查看完整需求',exact:true}).click();await page.locator('.requirement-text').getByText(/原始验收条目 120/).waitFor();
 for(const height of [900,600]){
  await page.setViewportSize({width,height});await input.fill('保留编辑中的需求\n'.repeat(8));await input.evaluate(node=>node.style.height='150px');
  const geometry=()=>page.evaluate(()=>{const content=document.querySelector('.workspace-content'),composer=document.querySelector('.workspace-composer'),box=content.getBoundingClientRect(),footer=composer.getBoundingClientRect();return{top:box.top,bottom:box.bottom,height:box.height,footerTop:footer.top,footerBottom:footer.bottom,viewport:innerHeight,scroll:content.scrollTop,maxScroll:content.scrollHeight-content.clientHeight,mainScroll:document.querySelector('#task-detail').scrollTop};});
  const beforeScroll=await geometry();assert.ok(beforeScroll.height>60);assert.ok(beforeScroll.bottom<=beforeScroll.footerTop+1,JSON.stringify(beforeScroll));assert.ok(beforeScroll.footerBottom<=beforeScroll.viewport);assert.ok(beforeScroll.maxScroll>100,'requirements have independently scrollable content');
  await page.locator('.workspace-content').evaluate(node=>node.scrollTop=node.scrollHeight);const afterScroll=await geometry();assert.ok(afterScroll.scroll>0);assert.ok(Math.abs(beforeScroll.footerTop-afterScroll.footerTop)<1,'scrolling content does not move the input');assert.equal(afterScroll.mainScroll,0);
  await page.getByRole('tab',{name:'执行',exact:true}).click();assert.ok((await input.inputValue()).includes('保留编辑中的需求'));await page.getByRole('tab',{name:'需求',exact:true}).click();
 }
 await page.setViewportSize({width,height:900});await input.fill('');await input.evaluate(node=>node.style.height='');
 assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),true);assert.deepEqual(pageErrors,[]);
 if(process.env.AUTO_MONITOR_UI_SCREENSHOTS){await mkdir(process.env.AUTO_MONITOR_UI_SCREENSHOTS,{recursive:true});await page.getByRole('button',{name:'返回需求总览',exact:true}).click();await page.locator('.workspace-content').evaluate(node=>node.scrollTop=0);await page.screenshot({path:path.join(process.env.AUTO_MONITOR_UI_SCREENSHOTS,`reviewer-intake-${width}.png`)});await writeFile(path.join(process.env.AUTO_MONITOR_UI_SCREENSHOTS,`requirements-coverage-${width}.json`),JSON.stringify(await page.coverage.stopJSCoverage()));}
});
