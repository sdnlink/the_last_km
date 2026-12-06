// Evaluated only by a feature-gated native CI binary inside its real WebView.
if (!window.__nativeAcceptanceStarted) {
 window.__nativeAcceptanceStarted=true;
 const observed=[],errors=[];window.addEventListener('error',event=>errors.push(event.message));
 const delay=ms=>new Promise(resolve=>setTimeout(resolve,ms));
 const wait=async(predicate,label)=>{const end=Date.now()+30000;while(Date.now()<end){if(await predicate()){observed.push(label);return;}await delay(80);}throw Error('Timeout: '+label);};
 const invoke=(command,args={})=>window.__TAURI__.core.invoke(command,args);
 const button=text=>[...document.querySelectorAll('button')].find(node=>node.textContent.trim()===text&&!node.hidden&&node.getClientRects().length);
 const fill=(form,name,value)=>{const field=form.elements.namedItem(name);if(!field)throw Error('Missing field '+name);field.value=value;field.dispatchEvent(new Event('input',{bubbles:true}));};
 (async()=>{
  await wait(()=>document.querySelector('#create-task')&&!document.querySelector('.loading'),'shared page initialized');
  const lang=document.querySelector('#language-select');lang.value='zh-CN';lang.dispatchEvent(new Event('change'));
  if(config.phase===1){
   document.querySelector('#create-task').click();const form=document.querySelector('#create-form');
   fill(form,'name','跨平台桌面闭环');fill(form,'module-name','第一步');fill(form,'program',config.node);fill(form,'cwd',config.work);
   fill(form,'args',JSON.stringify(['-e',"require('fs').appendFileSync('calls','one\\n');console.log('桌面中文日志');setTimeout(()=>{},2500)"]));
   document.querySelector('#add-module').click();const fields=[...form.querySelectorAll('fieldset')];const second=fields.at(-1);
   for(const [key,value] of Object.entries({'module-name':'第二步',program:config.node,cwd:config.work,args:JSON.stringify(['-e',"require('fs').appendFileSync('calls','two\\n');console.log('桌面交付完成')"])})){second.querySelector(`[name="${key}"]`).value=value;}
   form.requestSubmit();await wait(()=>!document.querySelector('#create-dialog').open&&button('运行任务'),'task created through UI');button('运行任务').click();
   await wait(()=>document.querySelector('[data-module-id="module-1"] .stdout')?.textContent.includes('桌面中文日志'),'real child stdout in WebView');button('在模块结束后暂停').click();
   await wait(()=>document.querySelector('.task-status')?.dataset.state==='Paused','pause at module boundary');
  }else{
   await wait(()=>document.querySelector('.task-status')?.dataset.state==='Paused','checkpoint restored after restart');button('恢复任务').click();
   await wait(()=>document.querySelector('.task-status')?.dataset.state==='Succeeded','resumed second module');
   await wait(()=>document.querySelector('[data-module-id="module-2"] .stdout')?.textContent.includes('桌面交付完成'),'resumed output in WebView');
   const retention=document.querySelector('.retention-panel');retention.open=true;await wait(()=>!retention.querySelector('[type="submit"]').disabled,'task retention loaded');
   const checkbox=retention.querySelector('form>label input');checkbox.checked=false;checkbox.dispatchEvent(new Event('change'));const cap=retention.querySelector('[name="task-retention-max_aggregate_log_mb"]');cap.value='1';cap.dispatchEvent(new Event('input',{bubbles:true}));retention.querySelector('form').requestSubmit();
   await wait(()=>retention.querySelector('[role="status"]').textContent.includes('已保存'),'task retention saved');button('预览日志清理').click();
   await wait(()=>retention.querySelector('li code'),'cleanup inventory rendered');
   document.querySelector('#overview').click();await wait(()=>button('资源使用'),'overview opened');button('资源使用').click();const initialResources=await invoke('service_operation',{action:'resources',payload:{}});observed.push('resource snapshot: '+JSON.stringify(initialResources));if(initialResources.errors?.length)throw Error('Resource observation: '+initialResources.errors.join('; '));await wait(()=>document.querySelector('table[aria-label="运行进程树"] td'),'real system process tree');
   const resources=await invoke('service_operation',{action:'resources',payload:{}});if(!resources.disk?.available_bytes||!resources.system_memory?.MemTotal)throw Error('Missing platform resources');
   document.querySelector('#archives').click();await wait(()=>document.querySelector('.archive-page'),'archive page opened');
  }
  if(errors.length)throw Error(errors.join('; '));await invoke('acceptance_report',{result:{passed:true,observed,errors,viewport:{width:innerWidth,height:innerHeight}}});
 })().catch(error=>invoke('acceptance_report',{result:{passed:false,observed,error:String(error),stack:error.stack,errors}}));
}
