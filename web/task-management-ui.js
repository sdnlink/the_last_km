// AM-CONTRACT MENU3: CHAT_LAYOUT1 CHAT_LAYOUT2 CHAT_LAYOUT3 openCorrection(host) 可将原管理dialog以 open 属性内嵌放到左侧恢复区，关闭改为移除open并隐藏；其他入口先移回原page再showModal。；保留原报告revision和编辑DOM；菜单/任务切换保留草稿，旧revision保存仍由服务端拒绝，用户主动读取才替换输入。 输入由所属任务限定，错误在原界面显示，保留草稿和原版本校验。
// AM-CONTRACT RUI-03: 归档或删除成功后将已完成的操作交回工作区，失败保留当前页面。
const states={Pending:'待运行',Running:'运行中',Pausing:'暂停中',Paused:'已暂停',Stopping:'停止中',Stopped:'已停止',Interrupted:'运行中断',Succeeded:'已完成',Failed:'失败'};
const stamp=(seconds)=>{const time=document.createElement('time');if(seconds){const date=new Date(seconds*1000);time.dateTime=date.toISOString();time.textContent=date.toLocaleString(document.documentElement.lang);}else time.textContent='时间未记录';return time;};
export function taskManagement(task,transport,refresh,removed,report){
 const panel=document.createElement('dialog'),close=document.createElement('button'),actions=document.createElement('div'),error=document.createElement('p');panel.setAttribute('aria-label','修正角色报告');close.type='button';close.textContent='关闭';close.addEventListener('click',()=>panel.close());actions.className='management-actions';actions.hidden=true;error.setAttribute('role','alert');error.hidden=true;panel.className='task-management';panel.append(close,actions,error);let active=false,removing=false;
 const buttons=[];for(const [label,action] of [['归档任务','archive'],['删除任务','delete']]){const button=document.createElement('button');button.type='button';button.textContent=label;button.dataset.action=action;button.addEventListener('click',async()=>{if(removing)return;removing=true;buttons.forEach(b=>b.disabled=true);error.hidden=true;try{
   await transport.taskOperation(task.id,action);
   await removed(action);
  }catch(reason){error.hidden=false;error.textContent=reason.message||String(reason);report(error.textContent);}finally{removing=false;buttons.forEach(b=>b.disabled=active);}});buttons.push(button);actions.append(button);}

 let updateReport=()=>{};
 if(task.kind==='agent'){
  const details=document.createElement('details'),summary=document.createElement('summary'),form=document.createElement('form'),load=document.createElement('button'),label=document.createElement('label'),input=document.createElement('textarea'),status=document.createElement('p'),issue=document.createElement('p'),footer=document.createElement('div');
  summary.textContent='修正角色报告';load.type='button';load.textContent='读取当前报告';label.textContent='修正后的角色报告（JSON）';input.rows=14;input.dataset.userContent='';input.disabled=true;input.required=true;label.append(input);status.setAttribute('role','status');issue.setAttribute('role','alert');issue.hidden=true;footer.className='management-actions';
  const guide=document.createElement('section'),heading=document.createElement('h3'),originalError=document.createElement('pre'),steps=document.createElement('ol'),format=document.createElement('details'),formatLabel=document.createElement('summary'),schema=document.createElement('pre'),original=document.createElement('details'),originalLabel=document.createElement('summary'),originalJson=document.createElement('pre');
  guide.className='correction-guide';guide.hidden=true;heading.textContent='错误与修正指导';formatLabel.textContent='查看本轮 JSON 模板';originalLabel.textContent='查看原始报告';originalError.dataset.userContent='';schema.dataset.userContent='';originalJson.dataset.userContent='';
  format.append(formatLabel,schema);original.append(originalLabel,originalJson);guide.append(heading,originalError,steps,format,original);
  let revision=null,busy=false,template=null;
  const save=document.createElement('button'),resume=document.createElement('button');save.type='submit';save.textContent='保存修正';resume.type='button';resume.textContent='保存并续审';footer.append(save,resume);form.append(load,status,guide,label,issue,footer);details.append(summary,form);panel.append(details);
  function controls(){load.disabled=busy;input.disabled=busy||active||revision===null;save.disabled=resume.disabled=busy||active||revision===null;}
  function renderGuide(value){
   template=value.template||null;guide.hidden=false;originalError.textContent=value.error||'控制器未返回错误详情';schema.textContent=template?JSON.stringify(template,null,2):'';format.hidden=!template;originalJson.textContent=JSON.stringify(value.report,null,2);
   const instructions=['按原始错误修正报告，只修改需要修正的字段并保留有效证据。','提交一个 JSON 对象。task_id、candidate_id、input_revision 按本轮模板原样填写，包含空字符串。','保存会重新校验格式、版本与本轮任务。保存并续审会在通过校验后继续当前任务。'];
   if(template?.action==='submit_detail'){
    const limit=value.detail_field_max_bytes?'每字段最多 '+value.detail_field_max_bytes+' 个 UTF-8 字节。':'';
    instructions.splice(2,0,'在 design_details 中只填写模板指定的条目，plan 保持为空。模板中的输入、预期输出、实现方案、验证方式和结论按要求填写为非空字符串。'+limit);
   }
   if(value.stage==='plan_assignments'&&template?.action==='dispatch')instructions.splice(2,0,'plan 为派单对象数组。每条派单保留 id 和 depends_on，inputs、outputs 为字符串，boundaries、verification、test_files 为字符串数组。');
   if(value.error?.includes('.test_files')&&value.error.includes('already belongs'))instructions.splice(2,0,'按错误中的文件路径和任务编号找到原归属。复用已有测试时，从重复派单的 test_files 移除该路径，在 check_ids 引用相应回归检查。新增测试时使用独立路径。');
   steps.replaceChildren(...instructions.map(text=>{const item=document.createElement('li');item.textContent=text;return item;}));
  }
  // AM-CONTRACT UI-FIX: 使用服务端模板核对版本绑定，失败保留编辑内容和原始错误。
  async function read(){
   busy=true;controls();issue.hidden=true;guide.hidden=true;
   try{
    const value=await transport.taskOperation(task.id,'report-draft');
    if(!value.available){revision=null;status.textContent=value.reason;return;}
    renderGuide(value);
    if(!value.can_edit){revision=null;status.textContent='请先暂停或停止任务，再修正角色报告';return;}
    revision=value.revision;input.value=JSON.stringify(value.report,null,2);status.textContent=value.stage+' · '+value.call+' 次调用';
   }catch(reason){issue.textContent=reason.message||String(reason);issue.hidden=false;}
   finally{busy=false;controls();}
  }
  function parseCorrection(){
   let result;
   try{result=JSON.parse(input.value);}catch(reason){throw Error('JSON 语法错误：'+reason.message);}
   if(!result||typeof result!=='object'||Array.isArray(result))throw Error('修正报告须为一个 JSON 对象');
   if(template){
    if(result.version!==template.version)throw Error('报告版本须为 '+template.version+'，请按本轮 JSON 模板填写');
    for(const key of ['task_id','candidate_id','input_revision'])if(result[key]!==template[key])throw Error('报告绑定校验失败：'+key+' 须为 '+JSON.stringify(template[key]));
   }
   return result;
  }
  async function submit(continueTask){
   if(busy||active||revision===null)return;
   busy=true;controls();issue.hidden=true;let saved=false;
   try{
    const corrected=parseCorrection(),value=await transport.taskOperation(task.id,'retry-report',{report:corrected,revision});
    saved=true;revision=null;status.replaceChildren('修正已保存 · ',stamp(value.at));await refresh();
    if(continueTask){await transport.taskAction(task.id,'resume');await refresh();panel.close();}
   }catch(reason){issue.textContent=(saved?'修正已保存，续审未启动：':'')+(reason.message||String(reason));issue.hidden=false;}
   finally{busy=false;controls();}
  }
  load.addEventListener('click',()=>void read());details.addEventListener('toggle',()=>{if(details.open&&revision===null&&!busy)void read();});
  let home=null,inlineHost=null;
  panel.addEventListener('close',()=>{if(inlineHost&&!panel.open)inlineHost.hidden=true;});
  panel.openCorrection=host=>{
   home ||= panel.parentElement;
   if(panel.open)panel.close();
   inlineHost=host||null;
   if(host){host.replaceChildren(panel);host.hidden=false;panel.classList.add('inline-recovery');panel.setAttribute('open','');}
   else{home.append(panel);panel.classList.remove('inline-recovery');panel.showModal();}
   details.open=true;if(revision===null&&!busy)void read();
  };
  form.addEventListener('submit',event=>{event.preventDefault();void submit(false);});resume.addEventListener('click',()=>void submit(true));updateReport=controls;controls();
 }
 panel.update=(next,force=false)=>{const running=['Running','Pausing','Stopping'].includes(next.status);if(active===running||!panel.isConnected&&!force)return;active=running;buttons.forEach(b=>b.disabled=active||removing);updateReport();};panel.update(task);return panel;
}
export function initializeArchives(transport,refresh,chooseTask,showPage){
 const button=document.querySelector('#archives');let offset=0,generation=0;
 button.addEventListener('click',()=>{offset=0;void render();});
 async function render(){const version=++generation;const page=document.createElement('section');page.className='task-page archive-page';const heading=document.createElement('h1');heading.textContent='归档任务';const error=document.createElement('p');error.setAttribute('role','alert');error.hidden=true;const rows=document.createElement('div'),selected=document.createElement('section'),pagination=document.createElement('div');pagination.className='management-actions';const clear=document.createElement('button');clear.type='button';clear.textContent='清空归档任务';clear.addEventListener('click',async()=>{clear.disabled=true;try{for(;;){const batch=await transport.serviceOperation('archives',{limit:50});if(!batch.tasks.length)break;for(const task of batch.tasks){await transport.serviceOperation('delete-archive',{task_id:task.id});}}offset=0;await render();}catch(reason){error.hidden=false;error.textContent=reason.message||String(reason);clear.disabled=false;}});page.append(heading,clear,error,rows,pagination,selected);showPage(page);document.querySelector('#overview').setAttribute('aria-pressed','false');for(const task of document.querySelectorAll('.task-button'))task.setAttribute('aria-pressed','false');button.setAttribute('aria-pressed','true');document.title='归档任务 · Auto Monitor';
  const fail=reason=>{error.hidden=false;error.textContent=reason.message||String(reason);};
  try{const data=await transport.serviceOperation('archives',{offset,limit:50});if(version!==generation||!page.isConnected)return;
   if(!data.tasks.length){const empty=document.createElement('p');empty.textContent='暂无归档任务';rows.append(empty);}
   for(const task of data.tasks){const row=document.createElement('article');row.className='archive-row';row.dataset.archivedTaskId=task.id;const name=document.createElement('button');name.type='button';name.dataset.userContent='';name.textContent=task.name||task.id;const info=document.createElement('p');info.append(task.error||`${task.archive?.action==='delete'?'已移除':'已归档'} · ${states[task.status]||task.status} · `);if(!task.error)info.append(stamp(task.archive?.at));row.append(name,info);
    if(!task.error){const restore=document.createElement('button');restore.type='button';restore.textContent='恢复任务';restore.addEventListener('click',async()=>{restore.disabled=true;try{await transport.serviceOperation('restore-task',{task_id:task.id});await refresh();chooseTask(task.id);}catch(reason){fail(reason);restore.disabled=false;}});row.append(restore);const clean=document.createElement('button');clean.type='button';clean.textContent='清理归档';clean.setAttribute('aria-label',`清理归档：${task.name||task.id}`);clean.addEventListener('click',()=>void cleanArchive(task,selected,fail));row.append(clean);name.addEventListener('click',()=>void show(task,selected,fail));}else name.disabled=true;rows.append(row);
   }
   for(const [label,target] of [['上一页',offset-50],['下一页',data.next_offset]]){const nav=document.createElement('button');nav.type='button';nav.textContent=label;nav.disabled=target==null||target<0;nav.addEventListener('click',()=>{offset=target;void render();});pagination.append(nav);}
  }catch(reason){fail(reason);}
 }
 async function cleanArchive(task,selected,fail){
  const ticket=task.id;selected.dataset.taskId=ticket;selected.replaceChildren();const title=document.createElement('h2');title.dataset.userContent='';title.textContent=task.name||task.id;selected.append(title);
  try{const preview=await transport.serviceOperation('delete-preview',{task_id:ticket});if(!selected.isConnected||selected.dataset.taskId!==ticket)return;
   const list=document.createElement('ul');list.className='retention-candidates';for(const path of [...preview.paths,...preview.workspaces,...preview.attachments]){const item=document.createElement('li'),code=document.createElement('code');code.dataset.userContent='';code.textContent=path;item.append(code);list.append(item);}const apply=document.createElement('button');apply.type='button';apply.textContent='执行归档清理';selected.append(list,apply);
   apply.addEventListener('click',async()=>{apply.disabled=true;try{await transport.serviceOperation('delete-archive',{task_id:ticket,revision:preview.revision});await render();}catch(reason){fail(reason);apply.disabled=false;}});
  }catch(reason){fail(reason);}
 }
 async function show(task,selected,fail){selected.dataset.taskId=task.id;selected.replaceChildren();try{const data=await transport.serviceOperation('archive-detail',{task_id:task.id});if(!selected.isConnected||selected.dataset.taskId!==task.id)return;const title=document.createElement('h2');title.dataset.userContent='';title.textContent=task.name;const detail=document.createElement('details'),summary=document.createElement('summary'),body=document.createElement('pre');summary.textContent='检查点与交付证据';body.className='workflow-detail';body.dataset.userContent='';body.textContent=JSON.stringify(data,null,2);detail.append(summary,body);selected.append(title,detail);if(data.workflow_error){const error=document.createElement('p');error.setAttribute('role','alert');error.textContent=data.workflow_error;selected.append(error);}
   if(!data.task.modules.length)return;const form=document.createElement('form');form.className='archive-log-form';for(const [key,text] of [['module','日志模块'],['attempt','日志尝试编号'],['stream','日志流']]){const label=document.createElement('label');label.textContent=text;const input=document.createElement(key==='attempt'?'input':'select');input.name=key;input.setAttribute('aria-label',text);if(key==='attempt'){input.type='number';input.min='1';input.required=true;input.value=String(data.attempts[data.task.modules[0].id]||1);}else for(const [value,text] of key==='module'?data.task.modules.map(m=>[m.id,m.name]):[['stdout','stdout'],['stderr','stderr']]){const option=document.createElement('option');option.value=value;option.textContent=text;input.append(option);}label.append(input);form.append(label);}
   form.elements.module.addEventListener('change',()=>form.elements.attempt.value=String(data.attempts[form.elements.module.value]||1));const read=document.createElement('button'),more=document.createElement('button'),output=document.createElement('pre');read.type='submit';read.textContent='读取归档日志';more.type='button';more.textContent='继续读取日志';more.hidden=true;output.className='log-output';output.dataset.userContent='';form.append(read,more);selected.append(form,output);let discarded=null;let next=0,query=null,decoder=null,busy=false;
   async function logs(append){if(busy)return;busy=true;read.disabled=more.disabled=true;try{if(!append){query={module_id:form.elements.module.value,attempt:Number(form.elements.attempt.value),stream:form.elements.stream.value};discarded=null;next=0;output.textContent='';decoder=new TextDecoder();}const result=await transport.serviceOperation('archive-log',{task_id:task.id,...query,offset:next,...(discarded===null?{}:{discarded_bytes:discarded})});if(result.reset_required){output.textContent="";decoder=new TextDecoder();}discarded=result.discarded_bytes;output.setAttribute("aria-label",discarded?`日志前部已清理 ${discarded} B`:"日志内容");next=result.next_offset;output.textContent=(output.textContent+decoder.decode(new Uint8Array(result.bytes),{stream:!result.eof})).slice(-1024*1024);more.hidden=result.eof;}catch(reason){fail(reason);}finally{busy=false;read.disabled=more.disabled=false;}}
   form.addEventListener('submit',event=>{event.preventDefault();void logs(false);});more.addEventListener('click',()=>void logs(true));
  }catch(reason){fail(reason);}
 }
}
