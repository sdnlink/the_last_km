// Project preview configuration and lifecycle, shared by the toolbar and settings form.
export function previewPanel(task,transport,{active,onStatus,onBusy}={}){
 const panel=document.createElement('dialog'),summary=document.createElement('h2'),form=document.createElement('form'),error=document.createElement('p'),logs=document.createElement('details'),logTitle=document.createElement('summary'),log=document.createElement('pre');
 panel.className='preview-panel';panel.setAttribute('aria-label','预览设置');summary.textContent='预览设置';const close=document.createElement('button');close.type='button';close.textContent='关闭';close.setAttribute('aria-label','关闭预览设置');close.addEventListener('click',()=>panel.close());const header=document.createElement('div');header.className='preview-settings-heading';header.append(summary,close);error.setAttribute('role','alert');error.hidden=true;logTitle.textContent='预览日志';log.dataset.userContent='';log.className='workflow-detail';logs.append(logTitle,log);logs.hidden=true;
 const fields={};
 for(const [name,title,options] of [['repository','预览仓库',[]],['mode','预览类型',[['auto','自动识别'],['static','静态页面'],['vite','Vite 开发服务']]],['directory','项目内预览目录'],['backend','测试后端地址（可选）']]){
  const label=document.createElement('label'),input=document.createElement(options?'select':'input');label.textContent=title;input.name=name;input.setAttribute('aria-label',title);if(options)for(const [value,text] of options){const option=document.createElement('option');option.value=value;option.textContent=text;input.append(option);}else{input.value=name==='directory'?'.':'';input.defaultValue=input.value;input.maxLength=name==='backend'?500:4096;input.required=name==='directory';}label.append(input);form.append(label);fields[name]=input;
 }
 const applyButton=document.createElement('button');applyButton.type='submit';applyButton.textContent='应用并启动';form.append(applyButton);panel.append(header,form,error,logs);
 let timer=null,busy=false,loaded=false,dirty=false,last=null,revision=0,current=Promise.resolve(),disposed=false;
 function shown(){return !disposed&&active();}
 function schedule(){clearTimeout(timer);timer=null;if(shown()&&last&&['starting','ready'].includes(last.status))timer=setTimeout(()=>{timer=null;if(shown())void request('preview-status');},last.status==='starting'?500:5000);}
 function apply(value){if(disposed)return;const newMessage=value.message&&value.message!==last?.message;last=value;loaded=true;error.hidden=!value.message;if(value.message){error.textContent=value.message;if(newMessage&&shown())panel.reveal();}
  if(!dirty)for(const key of Object.keys(fields))if(value.preferences?.[key]!=null)fields[key].value=value.preferences[key];
  log.textContent=(value.log_truncated?'日志仅保留最近 1 MiB\n':'')+(value.log_tail||'');logs.hidden=!log.textContent;onStatus(value);schedule();
 }
 async function request(action,payload={}){
  const sentRevision=revision,readOnly=action==='preview-status';while(busy){if(readOnly||disposed)return;await current;}if(disposed)return;
  busy=true;let release;current=new Promise(resolve=>{release=resolve;});clearTimeout(timer);timer=null;error.hidden=true;if(!readOnly){applyButton.disabled=true;form.setAttribute('aria-busy','true');onBusy(true);}
  try{const value=await transport.taskOperation(task.id,action,payload);if(action==='preview-start'&&revision===sentRevision)dirty=false;apply(value);}catch(reason){if(!disposed){error.textContent=reason.message||String(reason);error.hidden=false;if(shown())panel.reveal();}}finally{busy=false;applyButton.disabled=false;form.removeAttribute('aria-busy');if(!readOnly)onBusy(false);release();schedule();}
 }
 form.addEventListener('input',()=>{dirty=true;revision++;});form.addEventListener('change',()=>{dirty=true;revision++;});form.addEventListener('submit',event=>{event.preventDefault();void request('preview-start',panel.preferences());});
 panel.update=workflow=>{const names=Object.keys(workflow.repositories||{});if(!names.length)names.push('main');const select=fields.repository,prior=select.value;if([...select.options].map(o=>o.value).join('\n')!==names.join('\n')){select.replaceChildren(...names.map(name=>{const option=document.createElement('option');option.value=option.textContent=name;return option;}));select.value=names.includes(prior)?prior:names.includes('main')?'main':names[0];}select.parentElement.hidden=names.length<2;};
 panel.visibilityChanged=()=>{if(!shown()){clearTimeout(timer);timer=null;}else if(!timer&&!busy){if(!loaded)void request('preview-status');else schedule();}};
 panel.reveal=()=>{if(!disposed&&!panel.open)panel.showModal();};
 panel.request=request;panel.preferences=()=>Object.fromEntries(new FormData(form));panel.dispose=()=>{disposed=true;panel.close();clearTimeout(timer);timer=null;};
 return panel;
}
