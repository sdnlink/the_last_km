import {previewPanel} from './preview-ui.js';

// The host WebView renders the project directly; no extra browser process or input proxy.
export function browserPanel(task,transport){
 const root=document.createElement('section');root.className='browser-panel';root.setAttribute('aria-label','任务浏览器');
 const toolbar=document.createElement('div'),state=document.createElement('span'),start=document.createElement('button'),reload=document.createElement('button'),stop=document.createElement('button'),external=document.createElement('a'),viewport=document.createElement('div'),empty=document.createElement('p');
 toolbar.className='browser-toolbar';toolbar.setAttribute('role','toolbar');toolbar.setAttribute('aria-label','浏览器操作');state.setAttribute('role','status');state.textContent='尚未启动';start.type=reload.type=stop.type='button';start.textContent='启动预览';reload.textContent='刷新页面';stop.textContent='停止预览';external.textContent='外部打开';external.target='_blank';external.rel='noopener noreferrer';reload.disabled=true;stop.hidden=external.hidden=true;
 viewport.className='browser-viewport';empty.textContent='尚未启动预览';viewport.append(empty);toolbar.append(start,reload,external,stop,state);
 let frame=null,url='',disposed=false,lastStatus='idle',busy=false;
 const config=previewPanel(task,transport,{active:shown,onStatus:apply,onBusy:value=>{busy=value;controls();}});config.classList.add('browser-preview-config');config.update({});root.append(toolbar,config,viewport);
 function shown(){return !disposed&&!document.hidden&&root.isConnected&&!root.closest('[hidden]');}
 function safeUrl(value){try{const parsed=new URL(value);return parsed.protocol==='http:'&&parsed.hostname==='127.0.0.1'&&!parsed.username&&!parsed.password?parsed.href:'';}catch{return '';}}
 function controls(){start.disabled=busy||lastStatus==='starting';stop.disabled=busy;reload.disabled=busy||!url;}
 function apply(value){
  if(disposed)return;
  const next=value.status==='ready'?safeUrl(value.url):'';
  state.textContent={idle:'尚未启动',starting:'启动中',ready:'预览已就绪',needs_input:'需要配置',failed:'启动失败',interrupted:'预览已中断'}[value.status]||value.status;
  start.hidden=!!next;start.disabled=value.status==='starting';stop.hidden=!['ready','starting'].includes(value.status);reload.disabled=!next;external.hidden=!next;
  if(next){external.href=next;external.title=next;if(!frame){frame=document.createElement('iframe');frame.title='项目预览';frame.setAttribute('sandbox','allow-scripts allow-same-origin allow-forms allow-popups');frame.referrerPolicy='no-referrer';viewport.replaceChildren(frame);}if(next!==url)frame.src=next;if(lastStatus!=='ready')config.open=false;
  }else{frame?.remove();frame=null;viewport.replaceChildren(empty);empty.textContent=value.status==='starting'?'正在启动预览…':'尚未启动预览';if(value.message)config.open=true;}
  url=next;lastStatus=value.status;controls();
 }
 start.addEventListener('click',()=>void config.request('preview-start',config.preferences()));stop.addEventListener('click',()=>void config.request('preview-stop'));reload.addEventListener('click',()=>{if(frame&&url)frame.src=url;});
 external.addEventListener('click',event=>{if(globalThis.__TAURI__){event.preventDefault();void config.request('preview-open');}});
 const visibility=()=>config.visibilityChanged();const observer=new MutationObserver(visibility);observer.observe(document.querySelector('#task-detail'),{childList:true,attributes:true,subtree:true,attributeFilter:['hidden']});document.addEventListener('visibilitychange',visibility);
 root.dispose=()=>{disposed=true;frame?.remove();config.dispose();observer.disconnect();document.removeEventListener('visibilitychange',visibility);};root.update=workflow=>{config.update(workflow);visibility();};return root;
}
