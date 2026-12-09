// One policy editor for service settings, task overrides and creation.
export const retentionFields=[
 ['keep_turns','保留最近轮次（0 为全部）',100,10000],['min_age_days','日志至少保留天数',0,36500],
 ['max_aggregate_log_mb','单个聚合日志上限（MB，0 为不限）',16,1024],
 ['keep_archived_tasks','保留最近完成的归档任务',5,10000],['archive_min_age_days','完成归档至少保留天数',7,36500],
 ['keep_archive_bundles','保留最近审计归档副本',10,10000],['bundle_min_age_days','审计归档至少保留天数',90,36500]
];
function editor(root,prefix,groupPolicy=false){
 const fields={};const label=document.createElement('label'),auto=document.createElement('input');auto.type='checkbox';auto.name=prefix+'auto_prune';auto.defaultChecked=true;label.append(auto,'自动清理旧日志');root.append(label);fields.auto_prune=auto;
 const categories=new Map([
  ['keep_turns','运行日志'],['keep_archived_tasks','完成归档'],['keep_archive_bundles','审计归档'],
 ]);
 let group=root;
 for(const [key,title,value,max] of retentionFields){
  if(groupPolicy&&categories.has(key)){
   group=document.createElement('fieldset');
   const legend=document.createElement('legend');
   legend.textContent=categories.get(key);
   group.append(legend);
   root.append(group);
  }
  const label=document.createElement('label'),input=document.createElement('input');
  label.textContent=title;input.name=prefix+key;input.type='number';input.min='0';input.max=String(max);input.step='1';input.defaultValue=String(value);
  label.append(input);group.append(label);fields[key]=input;
 }
 return {fill:policy=>{for(const [key,input] of Object.entries(fields))if(input.type==='checkbox')input.checked=policy[key];else input.value=policy[key];},input:()=>Object.fromEntries(Object.entries(fields).map(([key,input])=>[key,input.type==='checkbox'?input.checked:Number(input.value)])),disable:disabled=>Object.values(fields).forEach(input=>input.disabled=disabled)};
}
export function retentionCreation(form){
 const panel=document.createElement('details'),summary=document.createElement('summary'),label=document.createElement('label'),inherit=document.createElement('input'),body=document.createElement('div');summary.textContent='日志保留策略';inherit.type='checkbox';inherit.name='retention-inherit';inherit.defaultChecked=true;label.append(inherit,'沿用全局保留策略');panel.append(summary,label,body);form.insertBefore(panel,form.querySelector('#create-error'));const edit=editor(body,'create-retention-');edit.disable(true);inherit.addEventListener('change',()=>edit.disable(inherit.checked));
 return {input:()=>inherit.checked?null:edit.input(),reset:()=>{inherit.checked=true;edit.disable(true);}};
}
export function retentionPanel(transport,taskId=null,scope=null){
 const panel=document.createElement('details'),summary=document.createElement('summary'),form=document.createElement('form'),body=document.createElement('div'),actions=document.createElement('div'),error=document.createElement('p'),status=document.createElement('p'),previewBox=document.createElement('div');summary.textContent='日志保留与清理';error.setAttribute('role','alert');error.hidden=true;status.setAttribute('role','status');actions.className='management-actions';panel.className='retention-panel';panel.append(summary,form,previewBox,error,status);
 if(taskId){body.className='retention-policy-fields';previewBox.className='retention-preview-results';}
 const edit=editor(body,taskId?'task-retention-':'global-retention-',Boolean(taskId));let view=null,preview=null,busy=false;
 const call=(action,payload={})=>taskId?transport.taskOperation(taskId,action,payload):transport.serviceOperation(action,{...(scope&&['retention-preview','retention-apply'].includes(action)?{scope}:{}),...payload});
 const inheritLabel=document.createElement('label'),inherit=document.createElement('input');inherit.type='checkbox';inheritLabel.append(inherit,'沿用全局保留策略');if(taskId)form.append(inheritLabel);form.append(body);
 const read=document.createElement('button'),save=document.createElement('button'),inspect=document.createElement('button'),apply=document.createElement('button');read.type=inspect.type=apply.type='button';save.type='submit';read.textContent='读取保留策略';save.textContent='保存保留策略';inspect.textContent='预览日志清理';inspect.dataset.action='retention-preview';apply.textContent='执行日志清理';apply.hidden=true;actions.append(read,save,inspect,apply);form.append(actions);edit.disable(true);save.disabled=true;
 function controls(){for(const button of [read,save,inspect,apply])button.disabled=busy||button===save&&!view;inherit.disabled=busy||!view;edit.disable(busy||!view||taskId&&inherit.checked);}
 function invalidate(){preview=null;apply.hidden=true;previewBox.replaceChildren();}
 async function operation(fn){if(busy)return;busy=true;error.hidden=true;controls();try{await fn();}catch(reason){error.hidden=false;error.textContent=reason.message||String(reason);}finally{busy=false;controls();}}
 async function load(){view=await call('retention-settings');edit.fill(view.policy);inherit.checked=view.inherited;invalidate();}
 read.addEventListener('click',()=>void operation(load));panel.addEventListener('toggle',()=>{if(panel.open&&!view&&!busy)void operation(load);});inherit.addEventListener('change',()=>{invalidate();controls();});body.addEventListener('input',invalidate);
 form.addEventListener('submit',event=>{event.preventDefault();void operation(async()=>{view=await call('retention-settings',{revision:view.revision,...(taskId&&inherit.checked?{inherit:true}:{policy:edit.input()})});edit.fill(view.policy);inherit.checked=view.inherited;invalidate();status.textContent='保留策略已保存，聚合日志上限从下次执行生效';});});
 inspect.addEventListener('click',()=>void operation(async()=>{if(!view)await load();preview=await call('retention-preview');previewBox.replaceChildren();const count=document.createElement('p');count.textContent=`可清理 ${preview.selected_files} 个文件 · ${(preview.candidate_bytes/1048576).toFixed(2)} MB`;previewBox.append(count);const list=document.createElement('ul');list.className='retention-candidates';for(const file of preview.files.slice(0,200)){const item=document.createElement('li'),path=document.createElement('code');path.dataset.userContent='';path.textContent=file.relative;item.append(path,` · ${file.selected?'清理':'保留'} · ${file.reason}`);list.append(item);}previewBox.append(list);apply.hidden=!preview.selected_files;status.textContent='检查点、交付证据和未知文件保留';}));
 apply.addEventListener('click',()=>void operation(async()=>{const result=await call('retention-apply',{revision:preview.revision});invalidate();const time=document.createElement('time');time.dateTime=new Date(result.at*1000).toISOString();time.textContent=new Date(result.at*1000).toLocaleString(document.documentElement.lang);status.replaceChildren(`已清理 ${result.removed_files} 个文件 · ${(result.reclaimed_bytes/1048576).toFixed(2)} MB · `,time);}));controls();return panel;
}
