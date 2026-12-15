// Evaluated only by a feature-gated native CI binary inside its real WebView.
if (!window.__nativeAcceptanceStarted) {
 window.__nativeAcceptanceStarted=true;
 const observed=[],errors=[];window.addEventListener('error',event=>errors.push(event.message));
 const delay=ms=>new Promise(resolve=>setTimeout(resolve,ms));
 const wait=async(predicate,label)=>{const end=Date.now()+(config.phase>=3?90000:30000);while(Date.now()<end){if(await predicate()){observed.push(label);return;}await delay(80);}throw Error('Timeout: '+label);};
 const invoke=(command,args={})=>window.__TAURI__.core.invoke(command,args);
 const button=text=>[...document.querySelectorAll('button')].find(node=>(node.getAttribute('aria-label')||node.textContent.trim())===text&&!node.hidden&&node.getClientRects().length);
 const fill=(form,name,value)=>{const field=form.elements.namedItem(name);if(!field)throw Error('Missing field '+name);field.value=value;field.dispatchEvent(new Event('input',{bubbles:true}));if(field.tagName==='SELECT')field.dispatchEvent(new Event('change',{bubbles:true}));};
 (async()=>{
  await wait(()=>document.querySelector('#create-form [name="worker-provider"]')&&!document.querySelector('.loading'),'shared page initialized');
  const lang=document.querySelector('#language-select');lang.value='zh-CN';lang.dispatchEvent(new Event('change'));
  // Run in the actual OS WebView so shared source alone cannot hide native-control drift.
  const assert=(condition,message)=>{if(!condition)throw Error(message);};
  const root=document.querySelector('.workspace'),divider=document.querySelector('#workspace-divider');
  assert(divider?.getAttribute('role')==='separator','Missing shared sidebar divider');
  const create=document.querySelector('#create-task'),select=document.querySelector('#create-form [name="task-kind"]'),checkbox=document.querySelector('#settings-form [name="clear-api-key"]');
  for(const control of [create,select,checkbox])assert(getComputedStyle(control).appearance==='none','Platform-native control appearance remains');
  assert(getComputedStyle(select).backgroundImage.includes('data:image/svg+xml'),'Shared select arrow missing');
  const before=JSON.parse(localStorage.getItem('auto-monitor-layout-v1'));
  divider.focus();divider.dispatchEvent(new KeyboardEvent('keydown',{key:'End',bubbles:true,cancelable:true}));
  assert(root.dataset.layoutMode==='custom'&&Math.abs(document.querySelector('aside').getBoundingClientRect().width/root.getBoundingClientRect().width-.45)<.02,'Shared divider did not resize');
  const layoutButton=document.querySelector('#layout-toggle');layoutButton.click();if(before?.mode==='custom'){layoutButton.click();}
  const theme=document.querySelector('#theme-toggle'),themeRoot=document.documentElement;
  const initialTheme=themeRoot.dataset.theme,initialColor=getComputedStyle(create).backgroundColor;
  const initialAccent=getComputedStyle(themeRoot).getPropertyValue('--accent').trim();
  theme.click();assert(themeRoot.dataset.theme!==initialTheme,'Theme switch failed');
  await wait(()=>getComputedStyle(themeRoot).getPropertyValue('--accent').trim()!==initialAccent&&getComputedStyle(create).backgroundColor!==initialColor,'shared button applies switched theme tokens');
  theme.click();
  await wait(()=>themeRoot.dataset.theme===initialTheme&&getComputedStyle(create).backgroundColor===initialColor,'shared button restores original theme');
  observed.push('shared native controls, theme tokens and adjustable sidebar');
  if(config.phase===1){
   document.querySelector('#create-task').click();const form=document.querySelector('#create-form');fill(form,'task-kind',config.phase===1?'command':'agent');
   fill(form,'name','跨平台桌面闭环');fill(form,'module-name','第一步');fill(form,'program',config.node);fill(form,'cwd',config.work);
   fill(form,'args',JSON.stringify(['-e',"require('fs').appendFileSync('calls','one\\n');console.log('桌面中文日志');setTimeout(()=>{},2500)"]));
   document.querySelector('#add-module').click();const fields=[...form.querySelectorAll('fieldset')];const second=fields.at(-1);
   for(const [key,value] of Object.entries({'module-name':'第二步',program:config.node,cwd:config.work,args:JSON.stringify(['-e',"require('fs').appendFileSync('calls','two\\n');console.log('桌面交付完成')"])})){second.querySelector(`[name="${key}"]`).value=value;}
   form.requestSubmit();await wait(()=>!document.querySelector('#create-dialog').open&&button('运行任务'),'task created through UI');button('运行任务').click();
   await wait(()=>document.querySelector('[data-module-id="module-1"] .stdout')?.textContent.includes('桌面中文日志'),'real child stdout in WebView');button('在模块结束后暂停').click();
   await wait(()=>document.querySelector('.task-status')?.dataset.state==='Paused','pause at module boundary');
  }else if(config.phase===2){
   await wait(()=>document.querySelector('.task-status')?.dataset.state==='Paused','checkpoint restored after restart');button('恢复任务').click();
   await wait(()=>document.querySelector('.task-status')?.dataset.state==='Succeeded','resumed second module');
   await wait(()=>document.querySelector('[data-module-id="module-2"] .stdout')?.textContent.includes('桌面交付完成'),'resumed output in WebView');
   const settingsTab=[...document.querySelectorAll('[role="tab"]')].find(node=>node.textContent==='任务配置');
   settingsTab.click();
   const settingsMenu=document.getElementById(settingsTab.getAttribute('popovertarget'));
   if(!settingsMenu.matches(':popover-open'))throw Error('Task settings menu did not open');
   button('日志保留与清理').click();
   if(settingsMenu.matches(':popover-open'))throw Error('Task settings menu did not close');
   const retention=document.querySelector('.task-page .retention-panel');await wait(()=>!retention.querySelector('[type="submit"]').disabled,'task retention loaded');
   const checkbox=retention.querySelector('form>label input');checkbox.checked=false;checkbox.dispatchEvent(new Event('change'));const cap=retention.querySelector('[name="task-retention-max_aggregate_log_mb"]');cap.value='1';cap.dispatchEvent(new Event('input',{bubbles:true}));retention.querySelector('form').requestSubmit();
   await wait(()=>retention.querySelector('[role="status"]').textContent.includes('已保存'),'task retention saved');button('预览日志清理').click();
   await wait(()=>retention.querySelector('li code'),'cleanup inventory rendered');
   document.querySelector('#overview').click();await wait(()=>button('资源使用'),'overview opened');button('资源使用').click();const initialResources=await invoke('service_operation',{action:'resources',payload:{}});observed.push('resource snapshot: '+JSON.stringify(initialResources));if(initialResources.errors?.length)throw Error('Resource observation: '+initialResources.errors.join('; '));await wait(()=>document.querySelector('table[aria-label="运行进程树"] td'),'real system process tree');
   const resources=await invoke('service_operation',{action:'resources',payload:{}});if(!resources.disk?.available_bytes||!resources.system_memory?.MemTotal)throw Error('Missing platform resources');
   document.querySelector('#archives').click();await wait(()=>document.querySelector('.archive-page'),'archive page opened');
  }else{
   if(config.phase===3){
    document.querySelector('#agent-settings').click();
    await wait(()=>document.querySelector('#settings-dialog').open,'executor settings opened');
    await wait(()=>!document.querySelector('#reload-provider').disabled,'executor profile loaded');
    await invoke('service_operation',{action:'agents-save',payload:{agents:[{id:'codex',executable:config.node}]}});
    document.querySelector('#reload-provider').click();
    await wait(()=>document.querySelector('#settings-form [name="executable"]').value===config.node&&!document.querySelector('#install-provider').disabled,'existing local executor loaded');
    document.querySelector('#install-provider').click();
    await wait(()=>document.querySelector('#provider-installation [role="status"]').textContent.includes('安装已就绪'),'background installation accepted through IPC');
    button('MCP').click();
    [...document.querySelectorAll('#settings-dialog summary')].find(node=>node.textContent==='MCP 模型工具').closest('details').open=true;
    const imports=document.querySelector('form[aria-label="MCP 配置导入"]');imports.closest('details').open=true;
    await wait(()=>!imports.querySelector('textarea').disabled,'MCP import ready');
    imports.querySelector('textarea').value=JSON.stringify({mcpServers:{'native-model':{command:config.node,args:[config.modelScript],cwd:config.project}}});
    button('识别粘贴配置').click();
    await wait(()=>imports.querySelector('[role="status"]').textContent.includes('识别到 1 个 MCP 服务'),'MCP definition recognized');
    button('导入 MCP').click();
    await wait(()=>imports.querySelector('[role="status"]').textContent==='MCP 已导入','MCP service imported through IPC');
    button('关闭设置').click();
    document.querySelector('#create-task').click();const form=document.querySelector('#create-form');fill(form,'task-kind',config.phase===1?'command':'agent');
    fill(form,'task-kind','agent');
    await wait(()=>[...form.querySelectorAll('datalist[data-mcp-servers] option')].some(option=>option.value==='native-model'),'saved MCP role choices loaded');
    form.querySelector('.role-options').open=true;form.querySelector('#create-runtime-options').open=true;
    fill(form,'name','跨平台 AI 开发闭环');fill(form,'requirement','交付 app.txt，独立核对实际内容后合回原分支');fill(form,'project-cwd',config.project);
    fill(form,'max-calls','20');fill(form,'max-minutes','2');assert(!form.querySelector('#create-check-options').open,'Advanced checks must stay optional');
    for(const role of ['worker','reviewer','referee']){
     fill(form,role+'-provider','mcp');fill(form,role+'-model','native-acceptance-model');fill(form,role+'-mcp-server','native-model');fill(form,role+'-mcp-tool','develop');
     fill(form,role+'-mcp-arguments',JSON.stringify({prompt:'{prompt}',context:'{context}',model:'{model}',read_only:'{read_only}'}));
    }
    assert(form.querySelector('#create-publication-policy').textContent.includes('main'),'Main publication policy missing');
    form.requestSubmit();
    await wait(()=>!document.querySelector('#create-dialog').open&&document.querySelector('[data-agent-task-id="task-2"]'),'AI task created through UI');
    if(config.platform==='win32'){
     const executable="'"+config.node.replaceAll("'","''")+"'";
     const checks={'check:1':`& ${executable} --check tests/delivery.test.cjs`,'check:2':`& ${executable} --test tests/delivery.test.cjs`};
     await invoke('task_operation',{taskId:'task-2',action:'checks',payload:{checks}});
    }
    button('运行任务').click();
    await wait(async()=>{
     const tasks=await invoke('list_tasks');const task=tasks.find(row=>row.id==='task-2');
     if(task&&['Failed','Stopped','AwaitingInput'].includes(task.status))throw Error('AI delivery failed: '+JSON.stringify(task));
     return task?.status==='Succeeded';
    },'MCP planning, worker verification, reviewer acceptance and Git delivery');
   }else{
    const installations=await invoke('service_operation',{action:'agents-installations',payload:{provider:'codex'}});
    if(installations.jobs.length!==1||installations.jobs[0].status!=='succeeded'||!installations.jobs[0].finished_at)throw Error('Installation receipt missing after restart');
    observed.push('installation receipt restored without repeating installer');
    await wait(()=>document.querySelector('.task-button[data-task-id="task-2"]'),'AI task restored after restart');document.querySelector('.task-button[data-task-id="task-2"]').click();
    await wait(()=>document.querySelector('[data-agent-task-id="task-2"]')&&document.querySelector('.task-status')?.dataset.state==='Succeeded','accepted AI status restored');
   }
   const doctor=await invoke('task_operation',{taskId:'task-2',action:'doctor',payload:{}});
   if(doctor.roles.length!==3||doctor.roles.some(row=>row.status!=='configured')||doctor.model_calls!==0||doctor.processes_started!==0)throw Error('Offline MCP diagnosis is incorrect: '+JSON.stringify(doctor));
   observed.push('MCP roles diagnosed without additional model calls');
   [...document.querySelectorAll('[role="tab"]')].find(node=>node.textContent==='交付').click();
   if(config.phase===3){
    [...document.querySelectorAll('[role="tab"]')].find(node=>node.textContent==='浏览器').click();
    const browser=document.querySelector('.browser-panel'),tools=document.querySelector('.browser-toolbar');
    if(!tools.closest('.task-toolbar')||document.querySelector('.task-heading,.task-page>.execution-summary'))throw Error('Workspace still has duplicate header rows');
    button('预览设置').click();await wait(()=>browser.querySelector('.preview-panel').open,'preview settings opened from the compact toolbar');
    button('关闭预览设置').click();await wait(()=>!browser.querySelector('.preview-panel').open,'preview settings closed without occupying the canvas');
    await wait(()=>button('启动预览')&&!button('启动预览').disabled,'preview start control ready');button('启动预览').click();
    await wait(()=>browser.querySelector('iframe')?.src.startsWith('http://127.0.0.1:'),'project rendered in the host WebView');
    const frame=browser.querySelector('iframe'),origin=new URL(frame.src).origin;let response=null;
    const receive=event=>{if(event.source===frame.contentWindow&&event.origin===origin&&event.data?.type==='native-preview-result')response=event.data;};
    window.addEventListener('message',receive);
    try{await wait(()=>{if(response)return true;frame.contentWindow.postMessage({type:'native-preview-input',text:'Auto Monitor'},origin);return false;},'project page input and click in the host WebView');}finally{window.removeEventListener('message',receive);}
    if(response.text!=='Hello Auto Monitor'||response.nativeBridge)throw Error('Project preview interaction or native bridge isolation failed: '+JSON.stringify(response));
    observed.push('project input and clicks in isolated host WebView without headless browser');
    await wait(()=>button('停止预览')&&!button('停止预览').disabled,'preview stop control ready');button('停止预览').click();
    await wait(()=>!browser.querySelector('iframe')&&document.querySelector('.browser-toolbar [role="status"]').textContent==='尚未启动','project preview stopped');
    [...document.querySelectorAll('[role="tab"]')].find(node=>node.textContent==='交付').click();
   }
   const history=document.querySelector('.history-panel');history.open=true;
   await wait(()=>history.querySelector('article[data-assignment-id="BUILD"] button'),'accepted delivery history rendered');
   history.querySelector('article[data-assignment-id="BUILD"] button').click();
   await wait(()=>document.querySelector('.git-detail-dialog[open]')?.textContent.includes('独立核对文件与真实断言日志，接收当前候选'),'immutable reviewer conclusion rendered');
   const dialog=document.querySelector('.git-detail-dialog[open]');
   if(!dialog.textContent.includes('已校验')||!dialog.textContent.includes('delivered by native MCP')||!dialog.querySelector('time[datetime]'))throw Error('Git delivery details or timestamps missing');
   observed.push('original branch commit, verified audit and timestamp visible');
   button('关闭提交详情').click();
  }
  if(config.phase>=3){
   const execution=[...document.querySelectorAll('[role="tab"]')].find(node=>node.textContent==='执行');
   execution.click();
   assert(document.querySelector('.execution-conclusions')&&document.querySelector('.execution-process')&&!document.querySelector('.execution-process').open,'Conclusion-first workspace missing');
   const menu=document.getElementById(execution.getAttribute('popovertarget'));
   const options=[...menu.querySelectorAll('[role=menuitemradio]')];
   assert(menu.matches(':popover-open')&&options.map(node=>node.textContent).join('|')==='执行结论|执行过程|原始日志与审查','Execution menu missing');
   options[1].click();await wait(()=>document.querySelector('.execution-process').open&&!document.querySelector('.execution-process').hidden,'process log view opened');
   execution.click();options[2].click();await wait(()=>document.querySelector('.execution-raw').open&&!document.querySelector('.execution-raw').hidden,'raw log view opened');
   execution.click();options[0].click();assert(document.querySelector('.log-tail-follow[aria-pressed=true]'),'Log follow control missing');
   assert(document.querySelector('.workspace-composer [type="submit"]')?.textContent==='分析并加入队列','Shared Reviewer intake composer missing');
   [...document.querySelectorAll('[role="tab"]')].find(node=>node.textContent==='需求').click();
   await wait(()=>document.querySelector('.requirement-text')?.textContent.includes('交付 app.txt'),'complete requirements visible in shared workspace');
   assert(document.documentElement.scrollWidth<=innerWidth,'Workspace overflows native window');
   observed.push('shared conclusions, Reviewer intake and complete requirements');
  }
  if(errors.length)throw Error(errors.join('; '));await invoke('acceptance_report',{result:{passed:true,observed,errors,viewport:{width:innerWidth,height:innerHeight}}});
 })().catch(error=>invoke('acceptance_report',{result:{passed:false,observed,error:String(error),stack:error.stack,errors,browserState:{status:document.querySelector('.browser-panel [role="status"]')?.textContent,error:document.querySelector('.browser-panel [role="alert"]')?.textContent,busy:document.querySelector('.browser-viewport')?.getAttribute('aria-busy'),buttons:[...document.querySelectorAll('.browser-toolbar button')].map(node=>({text:node.textContent,disabled:node.disabled}))}}}));
}
