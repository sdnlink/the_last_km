import {previewPanel} from './preview-ui.js';
export function browserPanel(task,transport){
 const root=document.createElement('section');root.className='browser-panel';root.setAttribute('aria-label','任务浏览器');
 const toolbar=document.createElement('div'),state=document.createElement('p'),error=document.createElement('p'),address=document.createElement('output'),viewport=document.createElement('div'),image=document.createElement('img'),placeholder=document.createElement('p'),inputForm=document.createElement('form'),input=document.createElement('input');toolbar.className='browser-toolbar';toolbar.setAttribute('role','toolbar');toolbar.setAttribute('aria-label','浏览器操作');state.setAttribute('role','status');state.textContent='浏览器未启动';error.setAttribute('role','alert');error.hidden=true;address.className='browser-address';address.dataset.userContent='';viewport.className='browser-viewport';viewport.tabIndex=0;viewport.setAttribute('aria-label','浏览器画面，点击交互，键盘输入');image.alt='当前项目预览';image.draggable=false;image.hidden=true;placeholder.textContent='打开项目预览';viewport.append(placeholder,image);
 const buttons={};for(const [key,label]of [['start','打开浏览器'],['reload','刷新页面'],['home','返回项目首页'],['stop','停止浏览器']]){const button=document.createElement('button');button.type='button';button.textContent=label;buttons[key]=button;toolbar.append(button);}
 const config=previewPanel(task,transport);config.classList.add('browser-preview-config');const summary=config.querySelector('summary');summary.textContent='项目预览';
 const label=document.createElement('label');label.textContent='浏览器输入';input.name='browser-text';input.maxLength=8192;input.autocomplete='off';label.append(input);const send=document.createElement('button');send.type='submit';send.textContent='输入文本';inputForm.className='browser-input';inputForm.append(label,send);
 root.append(toolbar,address,state,error,config,viewport,inputForm);let ready=false,busy=false,timer=null,connected=false,serial=0,current=Promise.resolve();
 function controls(){buttons.start.disabled=busy;for(const key of ['reload','home'])buttons[key].disabled=busy||!ready;buttons.stop.disabled=busy;input.disabled=send.disabled=busy||!ready;viewport.setAttribute('aria-busy',String(busy));}
 function shown(){return !document.hidden&&root.isConnected&&!root.closest('[hidden]');}
 function schedule(){clearTimeout(timer);if(ready&&shown())timer=setTimeout(()=>{if(shown())void request('browser-status');},1200);}
 function apply(result){ready=result.status==='ready';state.textContent=ready?'浏览器运行中':result.available===false?'内置浏览器不可用':'浏览器未启动';image.hidden=!ready;placeholder.hidden=ready;address.textContent=ready?result.url||'':'';root.dataset.browserSource=result.source||'';if(result.version)state.title=`${result.source==='bundled'?'内置浏览器':'浏览器'} ${result.version}`;if(ready&&result.image){image.src='data:image/jpeg;base64,'+result.image;image.dataset.width=result.width;image.dataset.height=result.height;}if(ready)config.open=false;controls();}
 async function request(action,payload={}){while(busy){if(action==='browser-status')return;await current;}busy=true;let release;current=new Promise(resolve=>release=resolve);const ticket=++serial;clearTimeout(timer);error.hidden=true;controls();try{
  if(action==='browser-start'){
   state.textContent='正在打开项目预览…';
   const runtime=await transport.taskOperation(task.id,'browser-status');
   if(runtime.available===false)throw Error('内置浏览器文件缺失，请重新安装 Auto Monitor');
   let preview=await transport.taskOperation(task.id,'preview-status');
   if(!['ready','starting'].includes(preview.status))preview=await transport.taskOperation(task.id,'preview-start',{});
   const deadline=Date.now()+30000;
   while(preview.status==='starting'&&Date.now()<deadline){await new Promise(resolve=>setTimeout(resolve,250));preview=await transport.taskOperation(task.id,'preview-status');}
   if(preview.status!=='ready'){config.open=true;throw Error(preview.message||'项目预览尚未就绪，请查看项目预览设置');}
  }
  const result=await transport.taskOperation(task.id,action,payload);if(ticket===serial)apply(result);
 }catch(reason){error.hidden=false;error.textContent=reason.message||String(reason);if(action==='browser-status'){ready=false;state.textContent='浏览器连接中断';}else if(action==='browser-start'){ready=false;state.textContent='浏览器未启动';}}finally{busy=false;release();controls();schedule();}}
 buttons.start.addEventListener('click',()=>void request('browser-start'));buttons.stop.addEventListener('click',()=>void request('browser-stop'));buttons.reload.addEventListener('click',()=>void request('browser-action',{kind:'reload'}));buttons.home.addEventListener('click',()=>void request('browser-action',{kind:'home'}));
 function position(event){const box=image.getBoundingClientRect();return{x:Math.max(0,Math.min(Number(image.dataset.width)-1,(event.clientX-box.left)*Number(image.dataset.width)/box.width)),y:Math.max(0,Math.min(Number(image.dataset.height)-1,(event.clientY-box.top)*Number(image.dataset.height)/box.height))};}
 image.addEventListener('click',event=>{const point=position(event);viewport.focus({preventScroll:true});if(ready)void request('browser-action',{kind:'click',...point});});
 viewport.addEventListener('wheel',event=>{if(!ready)return;event.preventDefault();if(!busy)void request('browser-action',{kind:'scroll',...position(event),delta_y:Math.max(-1200,Math.min(1200,event.deltaY))});},{passive:false});
 viewport.addEventListener('keydown',event=>{if(!ready||event.ctrlKey||event.metaKey||event.altKey)return;if(event.key.length===1){event.preventDefault();void request('browser-action',{kind:'text',text:event.key});}else if(['Enter','Tab','Backspace','Escape','ArrowUp','ArrowDown','ArrowLeft','ArrowRight'].includes(event.key)){event.preventDefault();void request('browser-action',{kind:'key',key:event.key});}});
 inputForm.addEventListener('submit',event=>{event.preventDefault();if(!ready||!input.value)return;const text=input.value;void request('browser-action',{kind:'text',text}).then(()=>{if(error.hidden&&input.value===text)input.value='';});});
 const visibility=()=>{config.visibilityChanged();if(shown()){if(!connected){connected=true;void request('browser-status');}else schedule();}else{connected=false;clearTimeout(timer);}};
 const observer=new MutationObserver(visibility);observer.observe(document.querySelector('#task-detail'),{childList:true,attributes:true,subtree:true,attributeFilter:['hidden']});document.addEventListener('visibilitychange',visibility);
 root.dispose=()=>{serial++;clearTimeout(timer);config.dispose();observer.disconnect();document.removeEventListener('visibilitychange',visibility);};root.update=workflow=>config.update(workflow);controls();return root;
}
